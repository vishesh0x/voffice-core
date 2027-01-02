use super::*;
use super::super::fx::{Dir, TransitionKind};
use super::super::style::{Dash, Line as StyleLine};

fn corpus(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/fixtures/corpus/{name}", env!("CARGO_MANIFEST_DIR")))
        .expect("corpus file")
}
fn complex() -> Vec<u8> {
    std::fs::read(format!("{}/tests/fixtures/complex/complex.pptx", env!("CARGO_MANIFEST_DIR")))
        .expect("complex file")
}
fn open(name: &str) -> PptxDoc {
    PptxDoc::from_bytes(&corpus(name)).expect("open corpus pptx")
}
fn reopen(d: &mut PptxDoc) -> PptxDoc {
    PptxDoc::from_bytes(&d.write()).expect("reopen written pptx")
}
fn texts(s: &SlideM) -> Vec<String> {
    s.shapes.iter().flat_map(|sh| sh.lines.iter().map(|l| l.text.clone())).collect()
}
fn all_texts(d: &Deck) -> Vec<String> {
    d.slides.iter().flat_map(texts).collect()
}
fn png() -> ImageInput {
    ImageInput { bytes: media::placeholder_poster(), ext: "png".into(), w_px: 1, h_px: 1 }
}

/// Slide 1 of launch.pptx with `shapes` added to its tree and a PNG as rId900.
fn with_shapes(shapes: &str) -> Deck {
    let mut e = read_entries(&corpus("launch.pptx")).unwrap();
    let slide = String::from_utf8(e.iter().find(|(n, _)| n == "ppt/slides/slide1.xml").unwrap().1.clone()).unwrap();
    set_entry(&mut e, "ppt/slides/slide1.xml", slide.replacen("</p:spTree>", &format!("{shapes}</p:spTree>"), 1).into_bytes());
    let rels = String::from_utf8(e.iter().find(|(n, _)| n == "ppt/slides/_rels/slide1.xml.rels").unwrap().1.clone()).unwrap();
    let rel = "<Relationship Id=\"rId900\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"../media/v900.png\"/>";
    set_entry(&mut e, "ppt/slides/_rels/slide1.xml.rels", rels.replacen("</Relationships>", &format!("{rel}</Relationships>"), 1).into_bytes());
    set_entry(&mut e, "ppt/media/v900.png", png().bytes);
    read(&write_entries(&e, false)).unwrap()
}

#[test]
fn custom_outlines_picture_fills_transparency_and_text_boxes() {
    let xf = "<a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"914400\" cy=\"914400\"/></a:xfrm>";
    let d = with_shapes(&format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"901\" name=\"Dot\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{xf}<a:custGeom><a:avLst/><a:gdLst/>\
         <a:pathLst><a:path w=\"100\" h=\"100\"><a:moveTo><a:pt x=\"100\" y=\"50\"/></a:moveTo><a:arcTo wR=\"50\" hR=\"50\" stAng=\"0\" swAng=\"21600000\"/><a:close/></a:path></a:pathLst>\
         </a:custGeom><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></p:spPr></p:sp>\
         <p:sp><p:nvSpPr><p:cNvPr id=\"902\" name=\"Photo frame\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{xf}<a:prstGeom prst=\"ellipse\"><a:avLst/></a:prstGeom>\
         <a:blipFill><a:blip r:embed=\"rId900\"><a:alphaModFix amt=\"50000\"/></a:blip><a:srcRect l=\"10000\"/><a:stretch><a:fillRect/></a:stretch></a:blipFill></p:spPr></p:sp>\
         <p:pic><p:nvPicPr><p:cNvPr id=\"903\" name=\"Hidden\"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed=\"rId900\"><a:alphaModFix amt=\"0\"/></a:blip>\
         <a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{xf}<a:prstGeom prst=\"roundRect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>\
         <p:sp><p:nvSpPr><p:cNvPr id=\"904\" name=\"Big title\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr>{xf}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr>\
         <p:txBody><a:bodyPr wrap=\"none\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\"><a:spAutoFit/></a:bodyPr><a:p><a:pPr><a:spcBef><a:spcPts val=\"600\"/></a:spcBef><a:spcAft><a:spcPct val=\"50000\"/></a:spcAft></a:pPr><a:r><a:rPr sz=\"7200\"/><a:t>Introduction</a:t></a:r></a:p></p:txBody></p:sp>"
    ));
    let s = &d.slides[0].shapes;
    let dot = s.iter().find(|sh| sh.fill == Some(0xFFFF0000u32 as i32) && sh.geom.starts_with("cust:")).expect("custom outline read");
    let o = super::super::geom::outline(&dot.geom, 100.0, 100.0, &[]);
    assert!(o.paths[0].cmds.len() >= 5, "a circle of curves: {:?}", o.paths[0].cmds);
    let frame = s.iter().find(|sh| sh.geom == "ellipse" && sh.image.is_some()).expect("picture fill read");
    assert!((frame.opacity - 0.5).abs() < 0.001 && frame.crop.is_some_and(|c| (c.left - 0.1).abs() < 0.001));
    let hidden = s.iter().find(|sh| sh.geom == "roundRect" && sh.image.is_some()).expect("picture cut to its shape");
    assert_eq!(hidden.opacity, 0.0);
    let title = s.iter().find(|sh| sh.lines.iter().any(|l| l.text == "Introduction")).unwrap();
    assert_eq!((title.text_fit, title.wrap), (2, false));
    assert_eq!(title.insets, vec![0.0; 4]);
    assert_eq!((title.lines[0].space_before, title.lines[0].space_after), (6.0, 36.0));
    // Shapes of the file keep the defaults: PowerPoint does not shrink text that has no autofit.
    assert!(d.slides[0].shapes.iter().filter(|sh| !sh.lines.is_empty()).all(|sh| sh.text_fit >= 0 && sh.insets.len() == 4));
}

#[test]
fn corpus_and_complex_read_and_round_trip() {
    for name in ["launch.pptx", "lo-launch.pptx", "classic-4x3.pptx", "notes.pptx", "poi-table_test.pptx"] {
        let deck = read(&corpus(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(!deck.slides.is_empty(), "{name} has slides");
        assert!(deck.w_pt > 0.0 && deck.h_pt > 0.0, "{name} size");
        let has_table = deck.slides.iter().any(|s| s.shapes.iter().any(|sh| sh.table.is_some()));
        assert!(!all_texts(&deck).is_empty() || has_table, "{name} has text/table: {:?}", all_texts(&deck));
        if name == "poi-table_test.pptx" {
            assert!(has_table, "poi table grid read");
        }
        let mut doc = open(name);
        assert_eq!(doc.version(), 0);
        assert!(!doc.changed());
        let back = reopen(&mut doc).deck();
        assert_eq!(back.slides.len(), deck.slides.len(), "{name} slide count after round trip");
        assert_eq!(all_texts(&back), all_texts(&deck), "{name} texts after round trip");
    }
    let deck = read(&complex()).expect("complex.pptx reads");
    assert!(!deck.slides.is_empty());
    assert!(!all_texts(&deck).is_empty(), "complex texts: {:?}", all_texts(&deck));
    let mut doc = PptxDoc::from_bytes(&complex()).unwrap();
    let back = reopen(&mut doc).deck();
    assert_eq!(back.slides.len(), deck.slides.len());
    assert_eq!(all_texts(&back), all_texts(&deck));
    // Tables and charts of the complex deck survive being read.
    let _ = deck.slides.iter().flat_map(|s| &s.shapes).filter(|sh| sh.table.is_some() || sh.chart.is_some()).count();
}

#[test]
fn table_style_gives_header_and_bands() {
    // PptxTableStyleTest: Medium Style 2 - Accent 1.
    let deck = open("poi-table_test.pptx").deck();
    let t = deck.slides.iter().flat_map(|s| &s.shapes).find(|sh| sh.table.is_some()).expect("a table");
    let fills = t.table_fill.as_ref().expect("table fills");
    assert_eq!(fills[0][0], Some(0xFF5B_9BD5u32 as i32));
    assert!(fills[1][0].is_some() && fills[2][0].is_some());
    assert_ne!(fills[1][0], fills[2][0]);
    assert_eq!(fills[1][0], fills[3][0]);
    assert_eq!(t.line, Some(-1), "white lines between cells");
}

#[test]
fn slide_edits_survive_saving() {
    // SlideEditTest.everything, on a PowerPoint-like and a notes-master-less file.
    for name in ["launch.pptx", "classic-4x3.pptx"] {
        let mut d = open(name);
        let n0 = d.deck().slides.len();
        assert!(d.add_slide(0, layout::CONTENT as i32, &["Agenda".into(), String::new(), "Plan\nBuild\nShip".into()]));
        let s = d.deck().slides.into_iter().nth(1).unwrap();
        assert_eq!(texts(&s), ["Agenda", "Plan", "Build", "Ship"], "{name}");
        assert!(s.shapes.iter().flat_map(|sh| &sh.lines).skip(1).all(|l| l.bullet), "{name} body bullets");
        assert!(d.add_text_box(1, "Note this"));
        let line = d
            .deck()
            .slides
            .into_iter()
            .nth(1)
            .unwrap()
            .shapes
            .into_iter()
            .flat_map(|sh| sh.lines)
            .find(|l| l.text == "Note this")
            .unwrap();
        d.format_line(
            line.ref_id.unwrap(),
            &LineFmt { bold: Some(true), italic: Some(true), size_pt: Some(32.0), color: Some(0xFFC0_0000u32 as i32), align: Some(1), ..Default::default() },
        );
        let bx = d.objects(1).into_iter().find(|o| o.kind == "text").unwrap();
        d.update_object(1, bx.id, 0.1, 0.7, 0.6, 0.2, None);
        d.reorder_object(1, bx.id, false);
        d.set_background(1, Some(0xFF20_3040u32 as i32));
        d.set_notes(1, "Speak slowly.\nThen demo.");
        d.set_transition(1, 2);
        d.set_transition(0, 1);
        assert!(d.changed());
        let mut back = reopen(&mut d);
        let deck = back.deck();
        assert_eq!(deck.slides.len(), n0 + 1, "{name}");
        let s = &deck.slides[1];
        let f = s.shapes.iter().flat_map(|sh| &sh.lines).find(|l| l.text == "Note this").unwrap();
        assert!(f.bold && f.italic, "{name}");
        assert!((f.size_pt - 32.0).abs() < 0.6, "{name} size {}", f.size_pt);
        assert_eq!(f.color, Some(0xFFC0_0000u32 as i32), "{name}");
        assert_eq!(f.align, 1, "{name}");
        let o = back.objects(1).into_iter().find(|o| o.kind == "text").unwrap();
        assert!((o.x - 0.1).abs() < 0.01 && (o.y - 0.7).abs() < 0.01 && (o.w - 0.6).abs() < 0.01, "{name} box {o:?}");
        assert_eq!(s.bg, Some(0xFF20_3040u32 as i32), "{name}");
        assert_eq!(s.notes, "Speak slowly.\nThen demo.", "{name}");
        assert_eq!(s.transition, 2, "{name}");
        assert_eq!(deck.slides[0].transition, 1, "{name}");
        back.set_transition(1, 0);
        back.set_background(1, None);
        back.set_notes(1, "Changed");
        let again = reopen(&mut back).deck().slides.into_iter().nth(1).unwrap();
        assert_eq!(again.transition, 0, "{name}");
        assert_eq!(again.notes, "Changed", "{name}");
    }
}

#[test]
fn set_text_and_format_line_by_ref() {
    let mut d = open("launch.pptx");
    let line = d
        .deck()
        .slides
        .into_iter()
        .flat_map(|s| s.shapes)
        .flat_map(|sh| sh.lines)
        .find(|l| l.ref_id.is_some() && !l.words().trim().is_empty())
        .expect("an editable line");
    let ref_id = line.ref_id.unwrap();
    d.set_text(ref_id, "Replaced words");
    assert!(all_texts(&d.deck()).iter().any(|t| t.contains("Replaced words")));
    d.format_line(
        ref_id,
        &LineFmt {
            underline: Some(true),
            font: Some("Georgia".into()),
            list: Some(2),
            level: Some(1),
            spacing: Some(1.5),
            ..Default::default()
        },
    );
    let back = reopen(&mut d).deck();
    let l = back
        .slides
        .iter()
        .flat_map(|s| &s.shapes)
        .flat_map(|sh| &sh.lines)
        .find(|l| l.words().contains("Replaced words"))
        .expect("replaced line after reopen");
    assert!(l.underline);
    assert_eq!(l.font.as_deref(), Some("Georgia"));
    assert!(l.numbered(), "numbered prefix: {:?}", l.text);
    assert_eq!(l.level, 1);
    assert!((l.spacing - 1.5).abs() < 0.01);
    // The same ref still edits after other deck() calls.
    d.set_text(ref_id, "Again");
    assert!(all_texts(&d.deck()).iter().any(|t| t.contains("Again")));
}

#[test]
fn slide_order_duplicate_delete_add_layouts() {
    let mut d = open("launch.pptx");
    let n0 = d.deck().slides.len();
    let first_texts = texts(&d.deck().slides[0]);
    d.duplicate(0);
    assert_eq!(d.deck().slides.len(), n0 + 1);
    assert_eq!(texts(&d.deck().slides[1]), first_texts);
    d.move_slide(1, (n0) as i32);
    assert_eq!(texts(&d.deck().slides[n0 as usize]), first_texts);
    d.delete(n0 as i32);
    assert_eq!(d.deck().slides.len(), n0);
    for layout_id in layout::ALL {
        assert!(d.add_slide(0, layout_id as i32, &["T".into(), "Sub".into(), "One\nTwo".into(), "Three".into(), "H1".into(), "H2".into(), "Pic".into()]), "layout {layout_id}");
        d.delete(1);
    }
    assert_eq!(reopen(&mut d).deck().slides.len(), n0);
    // change_layout keeps the words and moves the boxes.
    assert!(d.add_slide(0, layout::CONTENT as i32, &["Head".into(), String::new(), "Body line".into()]));
    assert!(d.change_layout(1, layout::TITLE as i32));
    let s = d.deck().slides.into_iter().nth(1).unwrap();
    assert!(texts(&s).iter().any(|t| t == "Head"));
    assert!(texts(&s).iter().any(|t| t == "Body line"));
    assert!(d.change_layout(1, layout::BLANK as i32));
    assert!(!d.change_layout(1, 99));
    let back = reopen(&mut d).deck();
    assert!(texts(&back.slides[1]).iter().any(|t| t == "Head"));
}

#[test]
fn objects_shapes_pictures_groups_and_order() {
    let mut d = open("launch.pptx");
    assert!(d.add_slide(0, layout::BLANK as i32, &[]));
    assert!(d.add_shape(1, "ellipse", 0xFF4F_7CACu32 as i32));
    assert!(d.add_shape(1, "rightArrow", 0xFFED_7D31u32 as i32));
    assert!(d.add_picture(1, &png()));
    let objs = d.objects(1);
    assert_eq!(objs.len(), 3, "{objs:?}");
    assert_eq!(objs[0].kind, "ellipse");
    assert_eq!(objs[2].kind, "picture");
    let (a, b) = (objs[0].id, objs[1].id);
    d.update_object(1, a, 0.05, 0.05, 0.2, 0.2, Some(0xFF00_8000u32 as i32));
    d.set_fill(1, b, Some(0xFFFF_0000u32 as i32));
    d.set_outline(1, b, Some(0xFF00_0000u32 as i32), 2.5);
    d.set_rotation(1, b, 30.0);
    d.flip_object(1, b, true);
    let o = d.objects(1).into_iter().find(|o| o.id == b).unwrap();
    assert_eq!(o.color, Some(0xFFFF_0000u32 as i32));
    assert_eq!(o.outline, Some(0xFF00_0000u32 as i32));
    assert!((o.rotation - 330.0).abs() < 0.1, "flip mirrors rotation: {}", o.rotation);
    assert!(o.flip_h);
    // Drawing order, grouping, ungrouping, duplicating, removing.
    d.order_objects(1, &[a], 2);
    assert_eq!(d.objects(1).last().unwrap().id, a);
    d.order_objects(1, &[a], 3);
    assert_eq!(d.objects(1).first().unwrap().id, a);
    let group = d.group_objects(1, &[a, b]).expect("group");
    assert_eq!(d.objects(1).iter().find(|o| o.id == group).unwrap().kind, "group");
    assert!(d.deck().slides[1].shapes.iter().any(|sh| sh.geom == "ellipse"));
    let kids = d.ungroup_object(1, group);
    assert_eq!(kids.len(), 2);
    let copy = d.duplicate_object(1, a).expect("duplicate object");
    assert!(d.objects(1).iter().any(|o| o.id == copy));
    d.remove_object(1, copy);
    assert!(!d.objects(1).iter().any(|o| o.id == copy));
    // A line with ends.
    let line = d.add_line(1, "straightConnector1", 0xFF40_4040u32 as i32, 0, 1).expect("line");
    let o = d.objects(1).into_iter().find(|o| o.id == line).unwrap();
    assert_eq!(o.tail, 1);
    d.set_line_ends(1, line, 3, 0);
    let o = d.objects(1).into_iter().find(|o| o.id == line).unwrap();
    assert_eq!((o.head, o.tail), (3, 0));
    let mut back = reopen(&mut d);
    assert!(back.objects(1).iter().any(|o| o.kind == "ellipse"));
    assert!(back.objects(1).iter().any(|o| o.kind == "picture"));
    assert!(back.deck().slides[1].shapes.iter().any(|sh| sh.image.is_some()));
}

#[test]
fn tables_insert_edit_merge_split_style() {
    let mut d = open("launch.pptx");
    let id = d.add_table(0, 3, 2).expect("table");
    assert_eq!(d.table_cells(0, id).unwrap(), vec![vec!["", ""], vec!["", ""], vec!["", ""]]);
    assert!(!d.table_has_merged_cells(0, id));
    let cells = vec![
        vec!["Region".into(), "Sales".into()],
        vec!["North".into(), "120".into()],
        vec!["South\nEast".into(), "95".into()],
    ];
    assert!(d.set_table(0, id, &cells));
    let mut back = reopen(&mut d);
    assert_eq!(back.table_cells(0, id).unwrap(), cells);
    let drawn = back.deck().slides[0].shapes.iter().find(|sh| sh.table.is_some()).unwrap().clone();
    assert_eq!(drawn.table.as_ref().unwrap()[0][0], "Region");
    assert!(drawn.table_fill.is_some());
    // Wider, then shorter.
    let wider = vec![
        vec!["Region".into(), "Sales".into(), "Growth".into()],
        vec!["North".into(), "120".into(), "4%".into()],
        vec!["South\nEast".into(), "95".into(), "2%".into()],
        vec!["West".into(), "80".into(), "1%".into()],
    ];
    assert!(back.set_table(0, id, &wider));
    let mut back = reopen(&mut back);
    assert_eq!(back.table_cells(0, id).unwrap(), wider);
    let h = back.objects(0).into_iter().find(|o| o.id == id).unwrap().h;
    assert!(back.set_table(0, id, &wider[..2]));
    let mut back = reopen(&mut back);
    assert_eq!(back.table_cells(0, id).unwrap(), wider[..2]);
    assert!(back.objects(0).into_iter().find(|o| o.id == id).unwrap().h < h);
    // Merge, split, style.
    assert!(back.set_table(0, id, &wider));
    assert!(back.merge_table_cells(0, id, 0, 0, 0, 1));
    assert!(back.table_has_merged_cells(0, id));
    let merged_cells = back.table_cells(0, id).unwrap();
    assert!(merged_cells[0][0].contains("Region") && merged_cells[0][0].contains("Sales"), "{merged_cells:?}");
    let mut back = reopen(&mut back);
    assert!(back.table_has_merged_cells(0, id));
    assert!(back.split_table_cell(0, id, 0, 1));
    assert!(!back.table_has_merged_cells(0, id));
    assert!(back.set_table_style(0, id, "green"));
    assert_eq!(back.table_style_of(0, id).as_deref(), Some("green"));
    let mut back = reopen(&mut back);
    assert_eq!(back.table_style_of(0, id).as_deref(), Some("green"));
    let drawn = back.deck().slides[0].shapes.iter().find(|sh| sh.table.is_some()).unwrap().clone();
    assert_eq!(drawn.table_fill.as_ref().unwrap()[0][0], Some(0xFF70_AD47u32 as i32));
    assert!(back.set_table_style(0, id, "none"));
    assert_eq!(back.table_style_of(0, id), None);
    assert!(!back.set_table_style(0, id, "plaid"));
}

#[test]
fn links_alt_crop_replace_picture() {
    let mut d = open("launch.pptx");
    assert!(d.add_slide(0, layout::BLANK as i32, &[]));
    assert!(d.add_picture(1, &png()));
    assert!(d.add_shape(1, "rect", 0xFF4F_7CACu32 as i32));
    let objs = d.objects(1);
    let (pic, shape) = (objs[0].id, objs[1].id);
    d.set_link(1, shape, Some("https://example.com/page"));
    assert_eq!(d.link_of(1, shape).as_deref(), Some("https://example.com/page"));
    assert_eq!(d.deck().slides[1].shapes.iter().find(|sh| sh.key == Some(shape)).unwrap().link.as_deref(), Some("https://example.com/page"));
    d.set_alt_text(1, pic, Some("A tiny picture"));
    assert_eq!(d.alt_text_of(1, pic).as_deref(), Some("A tiny picture"));
    assert!(d.set_crop(1, pic, Some(SCrop { left: 0.1, top: 0.2, right: 0.1, bottom: 0.0 })));
    let crop = d.crop_of(1, pic).unwrap();
    assert!((crop.left - 0.1).abs() < 0.001 && (crop.top - 0.2).abs() < 0.001);
    assert!(d.replace_picture(1, pic, &png()));
    let mut back = reopen(&mut d);
    assert_eq!(back.link_of(1, shape).as_deref(), Some("https://example.com/page"));
    assert_eq!(back.alt_text_of(1, pic).as_deref(), Some("A tiny picture"));
    assert!(back.crop_of(1, pic).is_some());
    back.set_link(1, shape, None);
    assert_eq!(back.link_of(1, shape), None);
    back.set_alt_text(1, pic, Some("  "));
    assert_eq!(back.alt_text_of(1, pic), None);
    assert!(back.set_crop(1, pic, None));
    assert_eq!(back.crop_of(1, pic), None);
    assert!(!back.set_crop(1, shape, Some(SCrop::default())));
}

#[test]
fn charts_insert_edit_and_embedded_workbook() {
    let mut d = open("launch.pptx");
    let id = d
        .add_chart(0, 0, &["Q1".into(), "Q2".into()], &[("Sales".into(), vec![10.0, 20.0]), ("Costs".into(), vec![4.0, 6.0])], "Results")
        .expect("chart");
    let chart = d.chart_of(0, id).expect("chart data");
    assert_eq!(chart.kind, 0);
    assert_eq!(chart.categories, ["Q1", "Q2"]);
    assert_eq!(chart.series[0], ("Sales".into(), vec![10.0, 20.0]));
    assert_eq!(chart.title, "Results");
    assert!(d.objects(0).iter().any(|o| o.id == id && o.kind == "chart"));
    assert!(d.deck().slides[0].shapes.iter().any(|sh| sh.chart.as_ref().is_some_and(|c| c.title == "Results")));
    // The embedded workbook is in the package and is a real xlsx.
    let bytes = d.write();
    let entries = read_entries(&bytes).unwrap();
    let book = entries.iter().find(|(n, _)| n.starts_with("ppt/embeddings/")).expect("embedded workbook");
    assert_eq!(&book.1[..2], b"PK");
    let wb = crate::xlsx::read(&book.1).expect("embedded xlsx reads");
    assert_eq!(wb.sheets.len(), 1);
    // Edit the data; kind and look stay.
    assert!(d.update_chart(0, id, &["Jan".into(), "Feb".into(), "Mar".into()], &[("Only".into(), vec![1.0, 2.0, 3.0])], "New title"));
    let mut back = reopen(&mut d);
    let chart = back.chart_of(0, id).expect("chart after edit");
    assert_eq!(chart.categories, ["Jan", "Feb", "Mar"]);
    assert_eq!(chart.series, vec![("Only".to_string(), vec![1.0, 2.0, 3.0])]);
    assert_eq!(chart.title, "New title");
    for kind in 0..=3 {
        let cid = back.add_chart(0, kind, &["A".into()], &[("S".into(), vec![1.0])], "").expect("chart kind");
        assert_eq!(back.chart_of(0, cid).unwrap().kind, kind);
    }
    assert!(back.add_chart(0, 0, &[], &[("S".into(), vec![1.0])], "").is_none());
}

#[test]
fn media_and_connectors() {
    let mut d = open("launch.pptx");
    assert!(d.add_slide(0, layout::BLANK as i32, &[]));
    assert!(d.add_shape(1, "rect", 0xFF4F_7CACu32 as i32));
    assert!(d.add_shape(1, "ellipse", 0xFFED_7D31u32 as i32));
    let objs = d.objects(1);
    let (a, b) = (objs[0].id, objs[1].id);
    d.update_object(1, a, 0.05, 0.4, 0.2, 0.2, None);
    d.update_object(1, b, 0.75, 0.4, 0.2, 0.2, None);
    let conn = d.connect_shapes(1, a, b, 1, 3, 0xFF40_4040u32 as i32, "bentConnector3").expect("connector");
    let c = d.connector_of(1, conn).expect("connector ends");
    assert_eq!((c.start_id, c.start_side, c.end_id, c.end_side), (Some(a), 1, Some(b), 3));
    let before = d.objects(1).into_iter().find(|o| o.id == conn).unwrap();
    assert!(before.x <= 0.26 && before.x + before.w >= 0.74, "routed between shapes: {before:?}");
    // Moving a shape re-routes its connector.
    d.update_object(1, b, 0.75, 0.05, 0.2, 0.2, None);
    let after = d.objects(1).into_iter().find(|o| o.id == conn).unwrap();
    assert!(after.y < before.y, "connector follows: {before:?} -> {after:?}");
    assert!(d.set_connector_ends(1, conn, Some(a), 0, None, 3));
    let c = d.connector_of(1, conn).unwrap();
    assert_eq!((c.start_id, c.start_side, c.end_id), (Some(a), 0, None));
    // Media: inserted, reported, kept through animations and saving.
    let media_id = d.add_media(1, b"fake-mp4-bytes", "video/mp4", media::VIDEO, None, "clip.mp4").expect("media");
    let m = d.media_of(1, media_id).expect("media data");
    assert_eq!(m.kind, media::VIDEO);
    assert_eq!(m.bytes, b"fake-mp4-bytes");
    assert!(m.poster.is_some());
    assert_eq!(d.objects(1).into_iter().find(|o| o.id == media_id).unwrap().kind, "video");
    assert!(d.deck().slides[1].shapes.iter().any(|sh| sh.media.as_ref().is_some_and(|m| m.bytes == b"fake-mp4-bytes")));
    d.set_builds(1, &[a], &[effects::FLY_IN]);
    let mut back = reopen(&mut d);
    assert!(back.media_of(1, media_id).is_some(), "media survives set_builds + save");
    assert_eq!(back.connector_of(1, conn).unwrap().start_id, Some(a));
    assert!(back.add_media(1, b"", "video/mp4", media::VIDEO, None, "").is_none());
    let audio = back.add_media(1, b"fake-mp3", "audio/mpeg", media::AUDIO, Some(&png()), "song.mp3").expect("audio");
    assert_eq!(back.media_of(1, audio).unwrap().kind, media::AUDIO);
    // Removing a shape frees its connector ends and drops its animations.
    back.remove_object(1, a);
    assert_eq!(back.connector_of(1, conn).unwrap().start_id, None);
    assert!(back.deck().slides[1].anims.iter().all(|an| an.key as i32 != a));
}

#[test]
fn transitions_builds_anims_hidden_numbers() {
    let mut d = open("launch.pptx");
    d.set_transition_fx(0, &Transition { kind: TransitionKind::Morph, duration_ms: 1500, direction: Dir::Left, advance_after_ms: Some(3000) });
    let deck = d.deck();
    assert_eq!(deck.slides[0].transition, TransitionKind::Morph.id() as i32);
    let fx = deck.slides[0].fx.expect("transition fx");
    assert_eq!(fx.kind, TransitionKind::Morph);
    assert_eq!(fx.advance_after_ms, Some(3000));
    // Builds: shapes appear on click.
    assert!(d.add_slide(0, layout::BLANK as i32, &[]));
    assert!(d.add_shape(1, "rect", 0xFF4F_7CACu32 as i32));
    assert!(d.add_shape(1, "ellipse", 0xFFED_7D31u32 as i32));
    let objs = d.objects(1);
    d.set_builds(1, &[objs[0].id, objs[1].id], &[effects::APPEAR, effects::ZOOM]);
    let s = d.deck().slides.into_iter().nth(1).unwrap();
    let builds: Vec<(i32, i32)> = s.shapes.iter().filter(|sh| sh.key.is_some()).map(|sh| (sh.build, sh.effect)).collect();
    assert_eq!(builds, [(1, effects::APPEAR), (2, effects::ZOOM)]);
    assert_eq!(s.anims.len(), 2);
    // Full animations incl. emphasis and a motion path.
    let anims = vec![
        Anim::new(objs[0].id as u32, EffectClass::Entrance, effects::FADE as u16, Trigger::OnClick, 0, 0),
        Anim::new(objs[0].id as u32, EffectClass::Emphasis, 0, Trigger::WithPrevious, 100, 800),
        Anim::new(objs[1].id as u32, EffectClass::Motion, 0, Trigger::AfterPrevious, 0, 2000),
    ];
    d.set_anims(1, &anims);
    let s = reopen(&mut d).deck().slides.into_iter().nth(1).unwrap();
    assert_eq!(s.anims.len(), 3, "{:?}", s.anims);
    assert_eq!(s.anims[1].class, EffectClass::Emphasis);
    assert_eq!(s.anims[2].class, EffectClass::Motion);
    d.set_anims(1, &[]);
    assert!(d.deck().slides[1].anims.is_empty());
    // Hidden + slide numbers.
    d.set_hidden(1, true);
    assert!(d.deck().slides[1].hidden);
    assert!(!d.caps().has_slide_numbers);
    d.set_slide_numbers(true);
    assert!(d.caps().has_slide_numbers);
    let mut back = reopen(&mut d);
    assert!(back.deck().slides[1].hidden);
    assert!(back.caps().has_slide_numbers);
    back.set_slide_numbers(false);
    assert!(!back.caps().has_slide_numbers);
    back.set_hidden(1, false);
    assert!(!reopen(&mut back).deck().slides[1].hidden);
}

#[test]
fn backgrounds_theme_and_slide_size() {
    let mut d = open("launch.pptx");
    let gradient = Fill::Linear { angle_deg: 90.0, stops: vec![(0.0, 0xFF20_3040), (1.0, 0xFF80_90A0)] };
    d.set_background_fill(0, Some(&gradient));
    let s = d.deck().slides.into_iter().next().unwrap();
    assert_eq!(s.bg, Some(0xFF20_3040u32 as i32));
    assert!(s.shapes.iter().any(|sh| sh.look.as_ref().is_some_and(|l| matches!(l.fill, Some(Fill::Linear { .. })))));
    assert!(d.set_background_picture(0, &png()));
    assert!(d.deck().slides[0].shapes.iter().any(|sh| sh.image.is_some() && sh.w == 1.0 && sh.h == 1.0));
    d.apply_background_to_all(0);
    let back = reopen(&mut d).deck();
    assert!(back.slides.iter().all(|s| s.shapes.iter().any(|sh| sh.image.is_some() && sh.w == 1.0)));
    // Theme read + apply.
    let mut d = open("launch.pptx");
    let theme = d.theme().expect("theme");
    let mut changed = theme.clone();
    changed.colors.accent[0] = 0xFF12_3456;
    changed.major_font = "Georgia".into();
    d.apply_theme(&changed);
    let back_theme = reopen(&mut d).theme().expect("theme after apply");
    assert_eq!(back_theme.colors.accent[0], 0xFF12_3456);
    assert_eq!(back_theme.major_font, "Georgia");
    // Shape style round trip.
    assert!(d.add_slide(0, layout::BLANK as i32, &[]));
    assert!(d.add_shape(1, "roundRect", 0xFF4F_7CACu32 as i32));
    let id = d.objects(1)[0].id;
    let style = ShapeStyle {
        fill: Some(Fill::Linear { angle_deg: 45.0, stops: vec![(0.0, 0xFFFF_0000), (1.0, 0xFF00_00FF)] }),
        line: Some(StyleLine { color: Some(0xFF00_0000), width_pt: 3.0, dash: Dash::Dash, head: 0, tail: 0 }),
        shadow: None,
        flip_h: true,
        flip_v: false,
        effects: None,
    };
    d.set_shape_style(1, id, &style);
    let read_back = d.shape_style(1, id).expect("shape style");
    assert!(matches!(read_back.fill, Some(Fill::Linear { .. })));
    assert_eq!(read_back.line.as_ref().unwrap().dash, Dash::Dash);
    assert!(read_back.flip_h);
    assert!(d.deck().slides[1].shapes.iter().any(|sh| sh.look.is_some()));
    // Slide size: 16:9 -> 4:3 ensure-fit rescales and reopens at the new size.
    let mut d = open("launch.pptx");
    let (w0, h0) = (d.w_pt(), d.h_pt());
    d.set_slide_size(720.0, 540.0, 1);
    assert!((d.w_pt() - 720.0).abs() < 0.1 && (d.h_pt() - 540.0).abs() < 0.1);
    let back = reopen(&mut d).deck();
    assert!((back.w_pt - 720.0).abs() < 0.1 && (back.h_pt - 540.0).abs() < 0.1, "{}x{} (was {w0}x{h0})", back.w_pt, back.h_pt);
    assert!(!all_texts(&back).is_empty());
}

#[test]
fn write_deck_reopens() {
    let mut title = SShape { x: 0.08, y: 0.3, w: 0.84, h: 0.2, center: true, key: Some(10), ..Default::default() };
    title.lines = vec![SLine { text: "Hello".into(), size_pt: 44.0, bold: true, color: Some(0xFF18_1816u32 as i32), ..Default::default() }];
    let mut body = SShape { x: 0.06, y: 0.33, w: 0.88, h: 0.6, key: Some(11), ..Default::default() };
    body.lines = vec![
        SLine { text: "First".into(), size_pt: 24.0, bullet: true, ..Default::default() },
        SLine { text: "2. Second".into(), size_pt: 24.0, prefix: "2. ".into(), ..Default::default() },
    ];
    let pic = SShape {
        x: 0.7,
        y: 0.05,
        w: 0.2,
        h: 0.2,
        image: Picture::of(media::placeholder_poster()),
        alt_text: Some("dot".into()),
        crop: Some(SCrop { left: 0.1, ..Default::default() }),
        key: Some(12),
        ..Default::default()
    };
    let conn = SShape {
        x: 0.1,
        y: 0.8,
        w: 0.5,
        h: 0.05,
        geom: "straightConnector1".into(),
        line: Some(0xFF40_4040u32 as i32),
        tail: 1,
        connector: Some(SConnector { start_id: Some(10), start_side: 2, end_id: Some(11), end_side: 0 }),
        key: Some(13),
        ..Default::default()
    };
    let media_shape = SShape {
        x: 0.8,
        y: 0.8,
        w: 0.15,
        h: 0.1,
        media: Some(SMedia { kind: media::AUDIO, mime: "audio/mpeg".into(), bytes: b"mp3".to_vec(), poster: None, name: "a.mp3".into() }),
        key: Some(14),
        ..Default::default()
    };
    let deck = Deck {
        slides: vec![
            SlideM { shapes: vec![title, body, pic, conn, media_shape], bg: Some(0xFFFF_F3E7u32 as i32), notes: "Note one\nNote two".into(), ..Default::default() },
            SlideM { shapes: vec![], hidden: true, ..Default::default() },
        ],
        w_pt: 960.0,
        h_pt: 540.0,
    };
    let bytes = write_deck(&deck);
    let back = read(&bytes).expect("written deck reads");
    assert_eq!(back.slides.len(), 2);
    assert!((back.w_pt - 960.0).abs() < 0.1);
    let texts = texts(&back.slides[0]);
    assert!(texts.iter().any(|t| t == "Hello"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "First"), "{texts:?}");
    assert_eq!(back.slides[0].bg, Some(0xFFFF_F3E7u32 as i32));
    assert_eq!(back.slides[0].notes, "Note one\nNote two");
    assert!(back.slides[1].hidden);
    assert!(back.slides[0].shapes.iter().any(|sh| sh.image.is_some()));
    assert!(back.slides[0].shapes.iter().any(|sh| sh.media.as_ref().is_some_and(|m| m.kind == media::AUDIO)));
    let conn_back = back.slides[0].shapes.iter().find(|sh| sh.connector.is_some()).expect("connector back");
    assert!(conn_back.connector.unwrap().start_id.is_some());
    // And it opens as an editor.
    let mut doc = PptxDoc::from_bytes(&bytes).unwrap();
    assert_eq!(doc.objects(0).len(), 5);
    assert!(doc.add_text_box(0, "More"));
    assert!(all_texts(&reopen(&mut doc).deck()).iter().any(|t| t == "More"));
}

#[test]
fn errors_and_caps() {
    assert!(read(b"not a zip").is_err());
    assert!(PptxDoc::from_bytes(b"PK\x03\x04 garbage").is_err());
    let empty = PptxDoc::new(Vec::new());
    assert_eq!(empty.version(), 0);
    let caps = open("launch.pptx").caps();
    assert!(caps.supports_objects && caps.edits_all_objects && caps.supports_tables && caps.supports_charts);
    assert!(caps.supports_media && caps.supports_connectors && caps.supports_chart_edit && caps.supports_layout_change);
    assert!(caps.supports_styles && caps.supports_groups && caps.supports_flip && caps.supports_links);
}

#[test]
fn libreoffice_opens_written_files() {
    // Validation only: skipped when soffice is absent.
    let Ok(soffice) = std::process::Command::new("which").arg("soffice").output() else { return };
    if !soffice.status.success() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("pptx-rs-lo-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let mut d = open("launch.pptx");
    assert!(d.add_slide(0, layout::CONTENT as i32, &["Agenda".into(), String::new(), "Plan".into()]));
    let _ = d.add_table(1, 2, 2);
    let _ = d.add_chart(1, 0, &["A".into()], &[("S".into(), vec![1.0])], "T");
    std::fs::write(dir.join("edited.pptx"), d.write()).unwrap();
    std::fs::write(dir.join("written.pptx"), write_deck(&d.deck())).unwrap();
    for name in ["edited.pptx", "written.pptx"] {
        let out = std::process::Command::new("soffice")
            .arg(format!("-env:UserInstallation=file://{}", dir.join("profile").display()))
            .args(["--headless", "--convert-to", "pdf", "--outdir"])
            .arg(&dir)
            .arg(dir.join(name))
            .output()
            .expect("run soffice");
        assert!(out.status.success(), "soffice {name}: {}", String::from_utf8_lossy(&out.stderr));
        assert!(dir.join(name.replace(".pptx", ".pdf")).exists(), "pdf for {name}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
