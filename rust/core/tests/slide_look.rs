//! How slides look: what a shape takes from the theme, tables with their styles, SmartArt, groups and paragraphs.

use documents_core::slides::model::{read_entries, set_entry, write_entries, Deck, DeckEditor, Recolor, SShape, SlideM};
use documents_core::slides::pptx::{self, PptxDoc};
use documents_core::slides::style::Fill;

const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D, 0x49, 0x48, 0x44, 0x52, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1F, 0x15, 0xC4, 0x89, 0, 0, 0, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78,
    0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0, 0x1F, 0, 5, 0, 1, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0, 0, 0, 0, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

/// A deck of one empty slide with `shapes` in its tree and more parts; `rels` go to the relationships of the slide.
fn deck(shapes: &str, rels: &[(&str, &str, &str)], parts: &[(&str, &[u8])]) -> Deck {
    let d = Deck { slides: vec![SlideM::default()], ..Default::default() };
    let mut e = read_entries(&pptx::write_deck(&d)).unwrap();
    let text = |e: &Vec<(String, Vec<u8>)>, n: &str| String::from_utf8(e.iter().find(|x| x.0 == n).unwrap().1.clone()).unwrap();
    let slide = text(&e, "ppt/slides/slide1.xml").replacen("</p:spTree>", &format!("{shapes}</p:spTree>"), 1);
    set_entry(&mut e, "ppt/slides/slide1.xml", slide.into_bytes());
    let new: String = rels
        .iter()
        .map(|(id, ty, to)| {
            let ty = if ty.contains("://") { ty.to_string() } else { format!("http://schemas.openxmlformats.org/officeDocument/2006/relationships/{ty}") };
            format!("<Relationship Id=\"{id}\" Type=\"{ty}\" Target=\"{to}\"/>")
        })
        .collect();
    let r = text(&e, "ppt/slides/_rels/slide1.xml.rels").replacen("</Relationships>", &format!("{new}</Relationships>"), 1);
    set_entry(&mut e, "ppt/slides/_rels/slide1.xml.rels", r.into_bytes());
    for (n, b) in parts {
        set_entry(&mut e, n, b.to_vec());
    }
    let mut doc = PptxDoc::from_bytes(&write_entries(&e, false)).unwrap();
    doc.set_exact(true);
    doc.deck()
}

fn xfrm(x: i64, y: i64, w: i64, h: i64) -> String {
    format!("<a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{w}\" cy=\"{h}\"/>")
}

fn sp(id: i32, pr: &str, rest: &str) -> String {
    format!("<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"s{id}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm>{}</a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>{pr}</p:spPr>{rest}</p:sp>", xfrm(914400, 914400, 1828800, 914400))
}

fn shape(d: &Deck, id: i32) -> &SShape {
    d.slides[0].shapes.iter().find(|s| s.key == Some(id)).unwrap_or_else(|| panic!("shape {id}"))
}

fn paras(ps: &str) -> String {
    format!("<p:txBody><a:bodyPr/><a:lstStyle/>{ps}</p:txBody>")
}

#[test]
fn a_table_has_its_sizes_merges_and_built_in_style() {
    let cell = |t: &str, a: &str, pr: &str| format!("<a:tc{a}><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang=\"en\"/><a:t>{t}</a:t></a:r></a:p></a:txBody>{pr}</a:tc>");
    let table = |id: &str| {
        format!(
            "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"7\" name=\"t\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm>{}</p:xfrm><a:graphic><a:graphicData uri=\"t\"><a:tbl>\
             <a:tblPr firstRow=\"1\" bandRow=\"1\">{id}</a:tblPr><a:tblGrid><a:gridCol w=\"1270000\"/><a:gridCol w=\"2540000\"/></a:tblGrid>\
             <a:tr h=\"381000\">{}{}</a:tr><a:tr h=\"254000\">{}{}</a:tr><a:tr h=\"254000\">{}{}</a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>",
            xfrm(0, 0, 3810000, 889000),
            cell("Head", " gridSpan=\"2\"", "<a:tcPr/>"),
            cell("", " hMerge=\"1\"", "<a:tcPr/>"),
            cell("a", "", "<a:tcPr marL=\"0\" anchor=\"ctr\"/>"),
            cell("b", "", "<a:tcPr><a:lnR w=\"25400\"><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></a:lnR><a:solidFill><a:srgbClr val=\"00FF00\"/></a:solidFill></a:tcPr>"),
            cell("c", "", "<a:tcPr/>"),
            cell("d", "", "<a:tcPr><a:noFill/></a:tcPr>"),
        )
    };
    // Light Style 2 - Accent 1, which this file does not define.
    let d = deck(&table("<a:tableStyleId>{69012ECD-51FC-41F1-AA8D-1B2483CD663E}</a:tableStyleId>"), &[], &[]);
    let s = shape(&d, 7);
    let g = s.grid.as_ref().unwrap();
    assert_eq!((g.cols.clone(), g.rows.clone()), (vec![100.0, 200.0], vec![30.0, 20.0, 20.0]));
    assert_eq!((g.cells[0][0].span, g.cells[0][1].span, g.cells[1][0].span), ((2, 1), (0, 0), (1, 1)));
    let Some(Fill::Solid(head)) = g.cells[0][0].fill else { panic!("the first row has the colour of the style") };
    assert_eq!(head >> 24, 0xFF);
    let l = &g.cells[0][0].lines[0];
    assert!(l.bold && l.color == Some(-1), "white and bold: {l:?}");
    assert_eq!((g.cells[1][0].insets[0], g.cells[1][0].anchor), (0.0, 1));
    assert_eq!(g.cells[1][1].fill, Some(Fill::Solid(0xFF00_FF00)));
    let right = g.cells[1][1].edges[1].as_ref().unwrap();
    assert_eq!((right.color, right.width_pt), (Some(0xFFFF_0000), 2.0));
    assert!(g.cells[1][0].edges[0].is_some() && g.cells[1][0].edges[1].is_none(), "only the outer lines: {:?}", g.cells[1][0].edges);
    assert_eq!(g.cells[2][1].fill, Some(Fill::None));
    assert_eq!(s.table.as_ref().unwrap()[1], ["a", "b"]);
    // A table without a style has thin lines around each cell.
    let d = deck(&table(""), &[], &[]);
    assert!(shape(&d, 7).grid.as_ref().unwrap().cells[2][0].edges.iter().all(|e| e.is_some()));
}

#[test]
fn a_smart_art_shows_its_drawing_and_without_it_its_texts() {
    let frame = format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"8\" name=\"sa\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm>{}</p:xfrm><a:graphic><a:graphicData uri=\"d\">\
         <dgm:relIds xmlns:dgm=\"http://schemas.openxmlformats.org/drawingml/2006/diagram\" r:dm=\"rId90\"/></a:graphicData></a:graphic></p:graphicFrame>",
        xfrm(1270000, 1270000, 2540000, 2540000)
    );
    let data = format!(
        "<dgm:dataModel xmlns:dgm=\"http://schemas.openxmlformats.org/drawingml/2006/diagram\" xmlns:a=\"{A}\"><dgm:ptLst><dgm:pt modelId=\"1\" type=\"doc\"/>\
         <dgm:pt modelId=\"2\"><dgm:t><a:p><a:r><a:t>One</a:t></a:r></a:p></dgm:t></dgm:pt><dgm:pt modelId=\"3\"><dgm:t><a:p><a:r><a:t>Two</a:t></a:r></a:p></dgm:t></dgm:pt></dgm:ptLst>\
         <dgm:extLst><a:ext uri=\"x\"><dsp:dataModelExt xmlns:dsp=\"http://schemas.microsoft.com/office/drawing/2008/diagram\" relId=\"rId91\"/></a:ext></dgm:extLst></dgm:dataModel>"
    );
    let drawing = format!(
        "<dsp:drawing xmlns:dsp=\"http://schemas.microsoft.com/office/drawing/2008/diagram\" xmlns:a=\"{A}\"><dsp:spTree><dsp:nvGrpSpPr/><dsp:grpSpPr/><dsp:sp><dsp:nvSpPr><dsp:cNvPr id=\"0\" name=\"\"/></dsp:nvSpPr>\
         <dsp:spPr><a:xfrm>{}</a:xfrm><a:prstGeom prst=\"ellipse\"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val=\"123456\"/></a:solidFill></dsp:spPr>\
         <dsp:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr sz=\"2000\"/><a:t>One</a:t></a:r></a:p></dsp:txBody><dsp:txXfrm>{}</dsp:txXfrm></dsp:sp></dsp:spTree></dsp:drawing>",
        xfrm(127000, 0, 1270000, 1270000),
        xfrm(254000, 127000, 1016000, 635000)
    );
    let rels = [("rId90", "diagramData", "../diagrams/data1.xml"), ("rId91", "http://schemas.microsoft.com/office/2007/relationships/diagramDrawing", "../diagrams/drawing1.xml")];
    let d = deck(&frame, &rels, &[("ppt/diagrams/data1.xml", data.as_bytes()), ("ppt/diagrams/drawing1.xml", drawing.as_bytes())]);
    let s = shape(&d, 8);
    assert_eq!((s.geom.as_str(), s.fill, s.lines[0].text.as_str(), s.lines[0].size_pt), ("ellipse", Some(0xFF12_3456u32 as i32), "One", 20.0));
    assert!((s.x * d.w_pt - 110.0).abs() < 0.1 && (s.y * d.h_pt - 100.0).abs() < 0.1, "{} {}", s.x * d.w_pt, s.y * d.h_pt);
    let b = s.text_box.unwrap();
    assert!((b[0] - 0.1).abs() < 0.001 && (b[1] - 0.1).abs() < 0.001 && (b[2] - 0.8).abs() < 0.001 && (b[3] - 0.5).abs() < 0.001, "{b:?}");
    // In a shape that is turned a quarter to the left the text stands upright at its place, in the colour of its kind.
    let turned = drawing.replacen("<a:xfrm>", "<a:xfrm rot=\"16200000\">", 1).replace("<dsp:txXfrm>", "<dsp:txXfrm rot=\"5400000\">").replace("<dsp:sp>", "<dsp:sp modelId=\"9\">")
        .replace("</dsp:spPr>", "</dsp:spPr><dsp:style><a:fontRef idx=\"minor\"><a:srgbClr val=\"FFFFFF\"/></a:fontRef></dsp:style>");
    let kinds = data.replace("</dgm:ptLst>", "<dgm:pt modelId=\"9\" type=\"pres\"><dgm:prSet presStyleLbl=\"node1\"/></dgm:pt></dgm:ptLst>");
    let colors = format!("<dgm:colorsDef xmlns:dgm=\"http://schemas.openxmlformats.org/drawingml/2006/diagram\" xmlns:a=\"{A}\"><dgm:styleLbl name=\"node1\"><dgm:txFillClrLst><a:srgbClr val=\"AA0000\"/></dgm:txFillClrLst></dgm:styleLbl></dgm:colorsDef>");
    let more = [rels[0], rels[1], ("rId92", "diagramColors", "../diagrams/colors1.xml")];
    let d = deck(&frame.replace("r:dm=\"rId90\"", "r:dm=\"rId90\" r:cs=\"rId92\""), &more, &[("ppt/diagrams/data1.xml", kinds.as_bytes()), ("ppt/diagrams/drawing1.xml", turned.as_bytes()), ("ppt/diagrams/colors1.xml", colors.as_bytes())]);
    let s = shape(&d, 8);
    assert_eq!((s.rotation.rem_euclid(360.0), s.text_turn, s.lines[0].color), (270.0, 90.0, Some(0xFFAA_0000u32 as i32)));
    // On the page its middle is at (50, 35) of the shape of 100 x 100, in the shape at (65, 50), and it is 50 wide and 80 high there.
    let b = s.text_box.unwrap();
    assert!([0.4, 0.1, 0.5, 0.8].iter().zip(b).all(|(a, b)| (a - b).abs() < 0.001), "{b:?}");
    let d = deck(&frame, &rels[..1], &[("ppt/diagrams/data1.xml", data.as_bytes())]);
    let words: Vec<_> = d.slides[0].shapes.iter().flat_map(|s| &s.lines).map(|l| l.text.as_str()).collect();
    assert_eq!(words, ["One", "Two"]);
    // The drawing can have a ground of its own.
    let data = data.replace("<dgm:extLst>", "<dgm:bg><a:solidFill><a:srgbClr val=\"00FF00\"/></a:solidFill></dgm:bg><dgm:whole/><dgm:extLst>");
    let d = deck(&frame, &rels, &[("ppt/diagrams/data1.xml", data.as_bytes()), ("ppt/diagrams/drawing1.xml", drawing.as_bytes())]);
    let s = shape(&d, 8);
    assert_eq!((s.geom.as_str(), s.fill), ("rect", Some(0xFF00_FF00u32 as i32)));
    assert!((s.w * d.w_pt - 200.0).abs() < 0.1 && (s.h * d.h_pt - 200.0).abs() < 0.1);
}

#[test]
fn a_group_turns_mirrors_and_fills_its_shapes() {
    let inner = format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"a\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm rot=\"600000\">{}</a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:grpFill/></p:spPr></p:sp>",
        xfrm(0, 0, 1270000, 1270000)
    );
    let group = |a: &str| {
        format!(
            "<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"2\" name=\"g\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm{a}>{}<a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"2540000\" cy=\"2540000\"/></a:xfrm>\
             <a:solidFill><a:srgbClr val=\"ABCDEF\"/></a:solidFill></p:grpSpPr>{inner}</p:grpSp>",
            xfrm(2540000, 1270000, 2540000, 2540000)
        )
    };
    // The box of the shape in points, and its turn. The group is from (200, 100) to (400, 300).
    let at = |a: &str| {
        let d = deck(&group(a), &[], &[]);
        let s = shape(&d, 2);
        assert_eq!(s.fill, Some(0xFFAB_CDEFu32 as i32));
        ((s.x * d.w_pt).round(), (s.y * d.h_pt).round(), s.rotation.round(), s.flip_h)
    };
    assert_eq!(at(""), (200.0, 100.0, 10.0, false));
    assert_eq!(at(" rot=\"5400000\""), (300.0, 100.0, 100.0, false));
    assert_eq!(at(" flipH=\"1\""), (300.0, 100.0, 350.0, true));
}

#[test]
fn paragraphs_have_the_measures_of_the_file() {
    let d = deck(
        &sp(
            5,
            "",
            &paras(
                "<a:p><a:pPr marL=\"342900\" indent=\"-342900\" algn=\"r\" rtl=\"1\"><a:lnSpc><a:spcPts val=\"2400\"/></a:lnSpc><a:buClr><a:srgbClr val=\"FF0000\"/></a:buClr><a:buSzPct val=\"80000\"/><a:buFont typeface=\"Wingdings\"/><a:buChar char=\"\u{F0D8}\"/>\
                 <a:tabLst><a:tab pos=\"914400\" algn=\"r\"/></a:tabLst></a:pPr><a:r><a:rPr sz=\"2000\" cap=\"all\" baseline=\"30000\" strike=\"sngStrike\" spc=\"300\"/><a:t>x</a:t></a:r></a:p>\
                 <a:p><a:pPr><a:buAutoNum type=\"arabicPeriod\" startAt=\"4\"/></a:pPr><a:r><a:t>four</a:t></a:r></a:p><a:p><a:pPr><a:buAutoNum type=\"arabicPeriod\" startAt=\"4\"/></a:pPr></a:p>\
                 <a:p><a:pPr><a:buAutoNum type=\"arabicPeriod\" startAt=\"4\"/></a:pPr><a:r><a:t>five</a:t></a:r></a:p>\
                 <a:p><a:r><a:t>Slide </a:t></a:r><a:fld id=\"{0}\" type=\"slidenum\"><a:t>99</a:t></a:fld></a:p>",
            ),
        ),
        &[],
        &[],
    );
    let l = &shape(&d, 5).lines;
    let p = l[0].para.as_ref().unwrap();
    assert_eq!((p.margin, p.indent, p.rtl, p.line_pt, p.mark_size, p.tabs.as_slice()), (27.0, -27.0, true, 24.0, 0.8, &[(72.0, 2)][..]));
    assert_eq!((l[0].bullet_char.as_str(), p.mark_color, l[0].align), ("➢", Some(0xFFFF_0000u32 as i32), 2));
    let r = &l[0].runs[0];
    assert_eq!((r.caps, r.rise, r.strike, r.letter_pt), (2, 30, true, 3.0));
    assert_eq!(l.iter().map(|l| l.prefix.as_str()).collect::<Vec<_>>(), ["", "4. ", "", "5. ", ""]);
    assert_eq!((l[4].text.as_str(), l[4].ref_id), ("Slide 1", None));
}

#[test]
fn pictures_repeat_and_change_their_colours() {
    let rels = [("rId90", "image", "../media/p.png")];
    let fill = "<a:blipFill dpi=\"72\"><a:blip r:embed=\"rId90\"><a:duotone><a:prstClr val=\"black\"/><a:srgbClr val=\"FF0000\"/></a:duotone></a:blip><a:tile tx=\"127000\" sx=\"200000\" sy=\"100000\" flip=\"x\" algn=\"ctr\"/></a:blipFill>";
    let d = deck(&format!("{}{}", sp(3, fill, ""), sp(4, "<a:pattFill prst=\"pct50\"><a:fgClr><a:srgbClr val=\"0000FF\"/></a:fgClr><a:bgClr><a:srgbClr val=\"FFFFFF\"/></a:bgClr></a:pattFill>", "")), &rels, &[("ppt/media/p.png", PNG)]);
    let s = shape(&d, 3);
    let t = s.tile.unwrap();
    assert_eq!((t.w, t.h, t.dx, t.align, t.flip), (2.0, 1.0, 10.0, (1, 1), (true, false)));
    assert_eq!(s.recolor, [Recolor::Duo(0xFF00_0000, 0xFFFF_0000)]);
    assert_eq!(s.recolor[0].on([255, 255, 255, 255]), [255, 0, 0, 255]);
    assert_eq!(s.recolor[0].on([0, 0, 0, 9]), [0, 0, 0, 9]);
    let p = shape(&d, 4);
    assert_eq!(p.image.as_ref().map(|i| (i.width, i.height)), Some((8, 8)));
    assert!(p.tile.is_some());
    // Half of the points are blue.
    let mut p = p.clone();
    p.plain_pattern();
    assert_eq!((p.fill, p.image), (Some(0xFF80_80FFu32 as i32), None));
}

#[test]
fn hidden_objects_do_not_show_and_nothing_wrong_stops_the_reader() {
    let hidden = sp(3, "<a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill>", "").replace("name=\"s3\"", "name=\"s3\" hidden=\"1\"");
    let odd = "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"9\" name=\"t\"/></p:nvGraphicFramePr><p:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/></p:xfrm><a:graphic><a:graphicData><a:tbl><a:tr><a:tc gridSpan=\"99\" rowSpan=\"-4\"/></a:tr>\
               <a:tr h=\"nan\"><a:tc/><a:tc vMerge=\"1\"/><a:tc rowSpan=\"9\"/></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>";
    let d = deck(&format!("{hidden}{odd}"), &[], &[]);
    assert!(d.slides[0].shapes.iter().all(|s| s.key != Some(3)));
    let g = shape(&d, 9).grid.clone().unwrap();
    assert_eq!((g.cells[0][0].span, g.cells[1][2].span, g.cells[1].len()), ((3, 1), (1, 1), 3));
}

#[test]
fn a_tiff_picture_has_its_size() {
    // One directory with a width of 300 (as a short) and a height of 70000 (as a long).
    let entry = |t: u16, kind: u16, v: u32, big: bool| {
        let two = |v: u16| if big { v.to_be_bytes() } else { v.to_le_bytes() };
        let mut o = Vec::new();
        o.extend(two(t));
        o.extend(two(kind));
        o.extend(if big { 1u32.to_be_bytes() } else { 1u32.to_le_bytes() });
        if kind == 3 {
            o.extend(two(v as u16));
            o.extend([0, 0]);
        } else {
            o.extend(if big { v.to_be_bytes() } else { v.to_le_bytes() });
        }
        o
    };
    for big in [false, true] {
        let mut b: Vec<u8> = if big { b"MM\0\x2A\0\0\0\x08\0\x02".to_vec() } else { b"II\x2A\0\x08\0\0\0\x02\0".to_vec() };
        b.extend(entry(256, 3, 300, big));
        b.extend(entry(257, 4, 70_000, big));
        assert_eq!(documents_core::office_logic::picture_size(&b), Some((300, 70_000)), "{big}");
        assert_eq!(documents_core::doc::picture::type_of(&b), Some("tiff"));
        assert_eq!(documents_core::office_logic::picture_size(&b[..20]), None);
    }
}

#[test]
fn a_date_field_shows_the_date_of_today() {
    let fld = |kind: &str, lang: &str| format!("<a:p><a:fld id=\"{{0}}\" type=\"{kind}\"><a:rPr lang=\"{lang}\"/><a:t>OLD</a:t></a:fld></a:p>");
    let d = deck(&sp(5, "", &paras(&[fld("datetime1", "de-DE"), fld("datetimeFigureOut", "en-US"), fld("slidecount", "en-US"), fld("x", "en-US")].concat())), &[], &[]);
    let l: Vec<&str> = shape(&d, 5).lines.iter().map(|l| l.text.as_str()).collect();
    let t = documents_core::office_more::Day::today();
    assert_eq!(l, [&format!("{:02}.{:02}.{}", t.day, t.month, t.year), "OLD", "1", "OLD"]);
    assert!(shape(&d, 5).lines.iter().all(|l| l.ref_id.is_none()));
}

#[test]
fn a_shape_can_show_the_ground_of_the_slide() {
    // The shape is the lower half of the left side.
    let own = sp(5, "", "").replacen("<p:sp>", "<p:sp useBgFill=\"1\">", 1).replace(&xfrm(914400, 914400, 1828800, 914400), &xfrm(0, 3429000, 6096000, 3429000));
    let on = |bg: &str| {
        let d = Deck { slides: vec![SlideM::default()], ..Default::default() };
        let mut e = read_entries(&pptx::write_deck(&d)).unwrap();
        let x = String::from_utf8(e.iter().find(|x| x.0 == "ppt/slides/slide1.xml").unwrap().1.clone()).unwrap();
        let from = x.find("<p:spTree>").unwrap();
        let head = &x[..x.find("<p:cSld").map(|i| i + x[i..].find('>').unwrap() + 1).unwrap()];
        let x = format!("{head}{bg}{}", x[from..].replacen("</p:spTree>", &format!("{own}</p:spTree>"), 1));
        set_entry(&mut e, "ppt/slides/slide1.xml", x.into_bytes());
        let d = PptxDoc::from_bytes(&write_entries(&e, false)).unwrap().deck();
        shape(&d, 5).look.as_ref().unwrap().fill.clone().unwrap()
    };
    assert_eq!(on("<p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"112233\"/></a:solidFill></p:bgPr></p:bg>"), Fill::Solid(0xFF11_2233));
    assert_eq!(on(""), Fill::Solid(0xFFFF_FFFF));
    // The lower half of a gradient that goes down.
    let g = on("<p:bg><p:bgPr><a:gradFill><a:gsLst><a:gs pos=\"0\"><a:srgbClr val=\"000000\"/></a:gs><a:gs pos=\"75000\"><a:srgbClr val=\"960000\"/></a:gs><a:gs pos=\"100000\"><a:srgbClr val=\"960000\"/></a:gs></a:gsLst><a:lin ang=\"5400000\"/></a:gradFill></p:bgPr></p:bg>");
    assert_eq!(g, Fill::Linear { angle_deg: 90.0, stops: vec![(0.0, 0xFF64_0000), (0.5, 0xFF96_0000), (1.0, 0xFF96_0000)] });
}

#[test]
fn a_table_can_have_its_own_fill_behind_its_cells() {
    let t = "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"7\" name=\"t\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1270000\" cy=\"127000\"/></p:xfrm><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblPr><a:solidFill><a:srgbClr val=\"0070C0\"/></a:solidFill></a:tblPr><a:tblGrid><a:gridCol w=\"1270000\"/></a:tblGrid><a:tr h=\"127000\"><a:tc><a:txBody><a:bodyPr/><a:p/></a:txBody><a:tcPr><a:noFill/></a:tcPr></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>";
    let d = deck(t, &[], &[]);
    let g = shape(&d, 7).grid.as_ref().unwrap();
    assert_eq!(g.back, Some(Fill::Solid(0xFF00_70C0)));
}

/// A shape of 720 x 360 points with its own outline.
fn free(guides: &str, rect: &str, paths: &str) -> String {
    sp(5, "<a:solidFill><a:srgbClr val=\"112233\"/></a:solidFill>", "").replace("<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>", &format!("<a:custGeom><a:avLst/><a:gdLst>{guides}</a:gdLst><a:ahLst/><a:cxnLst/>{rect}<a:pathLst>{paths}</a:pathLst></a:custGeom>")).replace(&xfrm(914400, 914400, 1828800, 914400), &xfrm(0, 0, 9144000, 4572000))
}

/// The points of the outline of shape 5, in hundredths of its box.
fn outline_of(d: &Deck) -> Vec<(i32, i32)> {
    use documents_core::slides::geom::{outline, PathCmd};
    let s = shape(d, 5);
    let o = outline(&s.geom, 100.0, 100.0, &s.adj);
    let at = |x: f32, y: f32| (x.round() as i32, y.round() as i32);
    o.paths.iter().flat_map(|p| &p.cmds).filter_map(|c| match *c { PathCmd::Move(x, y) | PathCmd::Line(x, y) | PathCmd::Cubic(_, _, _, _, x, y) | PathCmd::Quad(_, _, x, y) => Some(at(x, y)), PathCmd::Close => None }).collect()
}

#[test]
fn an_own_outline_can_use_formulas() {
    let gd = |n: &str, f: &str| format!("<a:gd name=\"{n}\" fmla=\"{f}\"/>");
    let go = |n: &str, x: &str, y: &str| format!("<a:{n}><a:pt x=\"{x}\" y=\"{y}\"/></a:{n}>");
    // Each kind of formula gives a place on a line; a name can come again with another value.
    let w = 9144000.0f64;
    let cases: [(&str, f64); 22] = [
        ("val 914400", 10.0),
        ("*/ w 1 4", 25.0),
        ("+- w 0 wd4", 75.0),
        ("+/ w w 4", 50.0),
        ("?: 1 wd10 w", 10.0),
        ("?: 0 wd10 w", 100.0),
        ("?: -5 wd10 w", 100.0),
        ("abs -914400", 10.0),
        ("max hc wd3", 50.0),
        ("min hc wd5", 20.0),
        ("pin wd10 w hc", 50.0),
        ("pin wd10 0 hc", 10.0),
        ("mod 2743200 3657600 0", 50.0),
        ("sqrt 836127360000", 10.0),
        ("cos w 3600000", 50.0),
        ("sin w 1800000", 50.0),
        ("tan hc cd8", 50.0),
        ("cat2 hc h h", 50.0 * 0.5f64.sqrt()),
        ("sat2 w h h", 100.0 * 0.5f64.sqrt()),
        ("at2 1 1", 2_700_000.0 / w * 100.0),
        ("*/ 3cd4 1 2", 8_100_000.0 / w * 100.0),
        ("*/ ssd2 1 1", 25.0),
    ];
    for (f, want) in cases {
        let d = deck(&free(&(gd("a", "val 7") + &gd("a", f)), "", &format!("<a:path>{}{}{}</a:path>", go("moveTo", "l", "t"), go("lnTo", "a", "vc"), go("lnTo", "r", "b"))), &[], &[]);
        assert_eq!(outline_of(&d), [(0, 0), (want.round() as i32, 50), (100, 100)], "{f}");
    }
    // A guide that builds on a guide, and a path with a size of its own.
    let d = deck(&free(&(gd("a", "*/ w 1 2") + &gd("b", "+- a wd4 0")), "", &format!("<a:path w=\"18288000\" h=\"100\">{}{}</a:path>", go("moveTo", "b", "0"), go("lnTo", "a", "50"))), &[], &[]);
    assert_eq!(outline_of(&d), [(38, 0), (25, 50)]);
    // A formula that is not one: a plain box, as before.
    let d = deck(&free(&gd("a", "foo 1 2"), "", &format!("<a:path>{}{}</a:path>", go("moveTo", "a", "0"), go("lnTo", "r", "50"))), &[], &[]);
    assert_eq!(shape(&d, 5).geom, "rect");
}

#[test]
fn the_text_of_an_own_outline_is_in_its_place() {
    let path = "<a:path w=\"100\" h=\"100\"><a:moveTo><a:pt x=\"0\" y=\"0\"/></a:moveTo><a:lnTo><a:pt x=\"100\" y=\"100\"/></a:lnTo></a:path>";
    let of = |r: &str| shape(&deck(&free("", r, path), &[], &[]), 5).text_box;
    assert_eq!(of("<a:rect l=\"wd4\" t=\"0\" r=\"r\" b=\"vc\"/>"), Some([0.25, 0.0, 0.75, 0.5]));
    assert_eq!(of("<a:rect l=\"l\" t=\"t\" r=\"r\" b=\"b\"/>"), None);
    assert_eq!(of("<a:rect l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>"), None);
    assert_eq!(of(""), None);
}

#[test]
fn a_shadow_can_be_larger_than_its_shape() {
    let of = |a: &str| {
        let d = deck(&sp(5, &format!("<a:solidFill><a:srgbClr val=\"FFFFFF\"/></a:solidFill><a:effectLst><a:outerShdw dist=\"12700\" {a}><a:srgbClr val=\"000000\"/></a:outerShdw></a:effectLst>"), ""), &[], &[]);
        let s = shape(&d, 5).look.as_ref().unwrap().shadow.clone().unwrap();
        (s.scale, s.from)
    };
    assert_eq!(of(""), ([1.0, 1.0], [0.5, 1.0]));
    assert_eq!(of("sx=\"110000\" sy=\"90000\" algn=\"ctr\""), ([1.1, 0.9], [0.5, 0.5]));
    assert_eq!(of("sx=\"110000\" algn=\"tl\""), ([1.1, 1.0], [0.0, 0.0]));
    assert_eq!(of("algn=\"r\""), ([1.0, 1.0], [1.0, 0.5]));
    assert_eq!(of("sx=\"nan\" sy=\"99900000\" algn=\"x\""), ([1.0, 10.0], [0.5, 1.0]));
}

#[test]
fn a_picture_can_be_smaller_than_its_box_and_a_fill_without_a_way_repeats() {
    let rel = [("rId9", "image", "../media/p.png")];
    let parts = [("ppt/media/p.png", PNG)];
    let pic = |r: &str| {
        let x = format!("<p:pic><p:nvPicPr><p:cNvPr id=\"5\" name=\"p\"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed=\"rId9\"/><a:srcRect {r}/><a:stretch/></p:blipFill><p:spPr><a:xfrm>{}</a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>", xfrm(0, 0, 914400, 914400));
        shape(&deck(&x, &rel, &parts), 5).crop
    };
    let c = pic("l=\"-50000\" t=\"-25000\" r=\"-50000\" b=\"-300000\"").unwrap();
    assert_eq!((c.left, c.top, c.right, c.bottom), (-0.5, -0.25, -0.5, -3.0));
    assert_eq!(pic("l=\"0\""), None);
    let fill = |way: &str| shape(&deck(&sp(5, &format!("<a:blipFill><a:blip r:embed=\"rId9\"/>{way}</a:blipFill>"), ""), &rel, &parts), 5).tile.is_some();
    assert!(fill(""));
    assert!(fill("<a:tile/>"));
    assert!(!fill("<a:stretch/>"));
}

#[test]
fn a_chart_has_its_own_names_of_the_theme_colours() {
    let chart = "<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><c:clrMapOvr bg1=\"accent2\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\"/><c:chart><c:plotArea><c:barChart><c:ser><c:idx val=\"0\"/><c:spPr><a:solidFill><a:schemeClr val=\"bg1\"/></a:solidFill></c:spPr><c:val><c:numLit><c:ptCount val=\"1\"/><c:pt idx=\"0\"><c:v>1</c:v></c:pt></c:numLit></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>";
    let frame = "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"5\" name=\"c\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1270000\" cy=\"1270000\"/></p:xfrm><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:chart xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" r:id=\"rId9\"/></a:graphicData></a:graphic></p:graphicFrame>";
    let d = deck(frame, &[("rId9", "chart", "../charts/chart1.xml")], &[("ppt/charts/chart1.xml", chart.as_bytes())]);
    let solid = format!("{:?}", d.slides[0].shapes[0].chart.as_ref().unwrap().look.as_ref().unwrap().groups[0].series[0].fill);
    assert!(!solid.contains("4294967295"), "{solid}");
}

#[test]
fn a_form_control_shows_its_picture() {
    let d = Deck { slides: vec![SlideM::default()], ..Default::default() };
    let mut e = read_entries(&pptx::write_deck(&d)).unwrap();
    let text = |e: &Vec<(String, Vec<u8>)>, n: &str| String::from_utf8(e.iter().find(|x| x.0 == n).unwrap().1.clone()).unwrap();
    let pic = format!("<p:pic><p:nvPicPr><p:cNvPr id=\"5\" name=\"c\"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed=\"rId9\"/><a:stretch/></p:blipFill><p:spPr><a:xfrm>{}</a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>", xfrm(1270000, 0, 2540000, 1270000));
    let control = format!("<p:controls><mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"><mc:Choice Requires=\"v\"><p:control spid=\"1\" name=\"c\" r:id=\"rId8\"/></mc:Choice><mc:Fallback><p:control name=\"c\" r:id=\"rId8\">{pic}</p:control></mc:Fallback></mc:AlternateContent></p:controls></p:cSld>");
    let slide = text(&e, "ppt/slides/slide1.xml").replacen("</p:cSld>", &control, 1);
    set_entry(&mut e, "ppt/slides/slide1.xml", slide.into_bytes());
    let r = text(&e, "ppt/slides/_rels/slide1.xml.rels").replacen("</Relationships>", "<Relationship Id=\"rId9\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"../media/p.png\"/></Relationships>", 1);
    set_entry(&mut e, "ppt/slides/_rels/slide1.xml.rels", r.into_bytes());
    set_entry(&mut e, "ppt/media/p.png", PNG.to_vec());
    let d = PptxDoc::from_bytes(&write_entries(&e, false)).unwrap().deck();
    let s = d.slides[0].shapes.iter().find(|s| s.image.is_some()).unwrap();
    assert!((s.x * d.w_pt - 100.0).abs() < 0.1 && (s.w * d.w_pt - 200.0).abs() < 0.1);
    // It is a picture of the control: the editor does not change it.
    assert_eq!(s.key, None);
}
