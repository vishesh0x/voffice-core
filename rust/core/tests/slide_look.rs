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
    let d = deck(&frame, &rels[..1], &[("ppt/diagrams/data1.xml", data.as_bytes())]);
    let words: Vec<_> = d.slides[0].shapes.iter().flat_map(|s| &s.lines).map(|l| l.text.as_str()).collect();
    assert_eq!(words, ["One", "Two"]);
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
