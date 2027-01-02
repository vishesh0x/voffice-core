use super::*;
use crate::slides::fx::{Dir, TransitionKind};
use crate::slides::style::{Dash, Line, Shadow};

fn res(dir: &str, name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/fixtures/{dir}/{name}", env!("CARGO_MANIFEST_DIR"))).expect("fixture")
}
fn corpus(name: &str) -> Vec<u8> {
    res("corpus", name)
}
fn open(name: &str) -> OdpDoc {
    OdpDoc::from_bytes(&corpus(name)).unwrap()
}
fn reopen(doc: &mut OdpDoc) -> OdpDoc {
    OdpDoc::from_bytes(&doc.write()).unwrap()
}
fn text(deck: &Deck) -> String {
    let mut out = String::new();
    for s in &deck.slides {
        for sh in &s.shapes {
            for l in &sh.lines {
                out.push_str(&l.text);
                out.push('\n');
            }
            if let Some(t) = &sh.table {
                for row in t {
                    out.push_str(&row.join(" | "));
                    out.push('\n');
                }
            }
            if let Some(c) = &sh.chart {
                out.push_str(&c.title);
                out.push('\n');
            }
        }
        out.push_str(&s.notes);
        out.push('\n');
    }
    out
}
fn png() -> ImageInput {
    ImageInput { bytes: media::placeholder_poster(), ext: "png".into(), w_px: 1, h_px: 1 }
}

#[test]
fn corpus_and_complex_read() {
    let deck = read(&corpus("launch.odp")).unwrap();
    assert_eq!(deck.slides.len(), 5);
    assert!(text(&deck).contains("Product launch"), "{}", text(&deck));
    assert!(deck.w_pt > deck.h_pt, "{}x{}", deck.w_pt, deck.h_pt);
    // a chart and a picture are in there somewhere
    assert!(deck.slides.iter().any(|s| s.shapes.iter().any(|sh| sh.chart.is_some())), "chart");
    assert!(deck.slides.iter().any(|s| s.shapes.iter().any(|sh| sh.image.is_some())), "picture");

    let notes = read(&corpus("notes.odp")).unwrap();
    assert_eq!(notes.slides.len(), 2);
    assert!(notes.slides[0].notes.contains("Remember to thank the team."), "{:?}", notes.slides[0].notes);

    // the flat form reads as the same deck
    let flat = read(&corpus("launch.fodp")).unwrap();
    assert_eq!(flat.slides.len(), deck.slides.len());
    assert!(text(&flat).contains("Product launch"));

    for name in ["complex.odp", "complex.fodp"] {
        let mut doc = OdpDoc::from_bytes(&res("complex", name)).unwrap();
        let d = doc.deck();
        assert!(d.slides.len() >= 20, "{name} slides {}", d.slides.len());
        let t = text(&d);
        for marker in ["COMPLEX-ODP-TITLE", "COMPLEX-ODP-BULLETS", "COMPLEX-ODP-SHAPES", "COMPLEX-ODP-IMAGE", "COMPLEX-ODP-SLIDE-20"] {
            assert!(t.contains(marker), "{name} contains {marker}");
        }
        assert!(d.slides[0].notes.contains("COMPLEX-ODP-NOTES-1"), "{name} notes");
        assert!(doc.add_slide(0, layout::CONTENT as i32, &["COMPLEX-ODP-NEW".into(), "".into(), "Alpha".into()]));
        doc.set_notes(1, "COMPLEX-ODP-NEW-NOTES");
        let back = reopen(&mut doc).deck();
        assert!(text(&back).contains("COMPLEX-ODP-NEW"), "{name} round-trip");
        assert_eq!(back.slides[1].notes, "COMPLEX-ODP-NEW-NOTES");
    }

    // LibreOffice's builds survive the read
    let builds = read(&res("fixtures", "lo-builds-from-pptx.odp")).unwrap();
    assert!(
        builds.slides.iter().any(|s| !s.anims.is_empty() || s.shapes.iter().any(|sh| sh.build > 0)),
        "builds/anims read"
    );
}

#[test]
fn master_artwork_and_line_breaks() {
    let ns = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
              xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" \
              xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" \
              xmlns:presentation=\"urn:oasis:names:tc:opendocument:xmlns:presentation:1.0\"";
    let styles = format!(
        "<office:document-styles {ns}><office:styles><style:style style:name=\"band\" style:family=\"graphic\">\
         <style:graphic-properties draw:fill=\"solid\" draw:fill-color=\"#e91e63\"/></style:style></office:styles>\
         <office:automatic-styles><style:page-layout style:name=\"PM1\"><style:page-layout-properties fo:page-width=\"25.4cm\" fo:page-height=\"14.29cm\" style:print-orientation=\"landscape\"/></style:page-layout></office:automatic-styles>\
         <office:master-styles><style:master-page style:name=\"HEADER\" style:page-layout-name=\"PM1\">\
         <draw:custom-shape draw:style-name=\"band\" svg:width=\"25.4cm\" svg:height=\"5cm\" svg:x=\"0cm\" svg:y=\"4cm\"><text:p/><draw:enhanced-geometry draw:type=\"ooxml-rect\"/></draw:custom-shape>\
         <draw:frame presentation:class=\"title\" presentation:placeholder=\"true\" svg:width=\"20cm\" svg:height=\"4cm\" svg:x=\"1cm\" svg:y=\"5cm\"><draw:text-box><text:p>Click to add title</text:p></draw:text-box></draw:frame>\
         </style:master-page></office:master-styles></office:document-styles>"
    );
    let content = format!(
        "<office:document-content {ns}><office:automatic-styles>\
         <style:style style:name=\"big\" style:family=\"text\"><style:text-properties fo:font-size=\"40pt\" fo:color=\"#ffffff\"/></style:style>\
         <style:style style:name=\"small\" style:family=\"text\"><style:text-properties fo:font-size=\"14pt\" fo:font-style=\"italic\"/></style:style>\
         </office:automatic-styles><office:body><office:presentation>\
         <draw:page draw:name=\"One\" draw:master-page-name=\"HEADER\"><draw:frame presentation:class=\"title\" svg:width=\"20cm\" svg:height=\"4cm\" svg:x=\"1cm\" svg:y=\"5cm\"><draw:text-box>\
         <text:p><text:span text:style-name=\"big\">Award recipient</text:span><text:span text:style-name=\"big\"><text:line-break/></text:span><text:span text:style-name=\"small\">Parker campaign</text:span></text:p>\
         </draw:text-box></draw:frame></draw:page></office:presentation></office:body></office:document-content>"
    );
    let entries: Entries = vec![
        ("mimetype".into(), b"application/vnd.oasis.opendocument.presentation".to_vec()),
        ("styles.xml".into(), styles.into_bytes()),
        ("content.xml".into(), content.into_bytes()),
    ];
    let mut doc = OdpDoc::new(entries);
    let slide = doc.deck().slides.into_iter().next().unwrap();
    let band = &slide.shapes[0];
    assert_eq!(band.fill, Some(0xFFE9_1E63_u32 as i32));
    assert!(band.w > 0.99, "band spans the slide: {}", band.w);
    assert!(slide.shapes.iter().all(|sh| sh.lines.iter().all(|l| !l.text.contains("Click to add"))));
    assert!(band.lines.iter().all(|l| l.ref_id.is_none()), "master shapes are not editable");

    let lines = slide.shapes.last().unwrap().lines.clone();
    assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Award recipient", "Parker campaign"]);
    assert_eq!(lines.iter().map(|l| l.size_pt).collect::<Vec<_>>(), [40.0, 14.0]);
    assert_eq!(lines.iter().map(|l| l.italic).collect::<Vec<_>>(), [false, true]);
    doc.set_text(lines[1].ref_id.unwrap(), "Acme campaign");
    let again = reopen(&mut doc).deck().slides[0].shapes.last().unwrap().lines.clone();
    assert_eq!(again.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Award recipient", "Acme campaign"]);
    assert_eq!(again[1].size_pt, 14.0);
}

#[test]
fn edit_round_trip() {
    let mut d = open("launch.odp");
    let n0 = d.deck().slides.len();
    assert!(d.add_slide(0, layout::CONTENT as i32, &["Agenda".into(), "".into(), "Plan\nBuild\nShip".into()]));
    let s = d.deck().slides[1].clone();
    let texts: Vec<&str> = s.shapes.iter().flat_map(|sh| sh.lines.iter().map(|l| l.text.as_str())).collect();
    assert_eq!(texts, ["Agenda", "Plan", "Build", "Ship"]);
    assert!(s.shapes.iter().flat_map(|sh| &sh.lines).skip(1).all(|l| l.bullet), "body lines are bullets");

    assert!(d.add_text_box(1, "Note this"));
    let line = d.deck().slides[1].shapes.iter().flat_map(|sh| &sh.lines).find(|l| l.text == "Note this").unwrap().clone();
    d.format_line(
        line.ref_id.unwrap(),
        &LineFmt { bold: Some(true), italic: Some(true), size_pt: Some(32.0), color: Some(0xFFC0_0000_u32 as i32), align: Some(1), ..Default::default() },
    );
    let box_ = d.objects(1).into_iter().find(|o| o.kind == "text").unwrap();
    d.update_object(1, box_.id, 0.1, 0.7, 0.6, 0.2, None);
    d.reorder_object(1, box_.id, false);
    d.set_background(1, Some(0xFF20_3040_u32 as i32));
    d.set_notes(1, "Speak slowly.\nThen demo.");
    d.set_transition(1, 2);
    d.set_transition(0, 1);
    assert!(d.changed() && d.version() > 0);

    let mut back = reopen(&mut d);
    let deck = back.deck();
    assert_eq!(deck.slides.len(), n0 + 1);
    let s = &deck.slides[1];
    let f = s.shapes.iter().flat_map(|sh| &sh.lines).find(|l| l.text == "Note this").unwrap();
    assert!(f.bold && f.italic);
    assert!((f.size_pt - 32.0).abs() < 0.6);
    assert_eq!(f.color, Some(0xFFC0_0000_u32 as i32));
    assert_eq!(f.align, 1);
    let o = back.objects(1).into_iter().find(|o| o.kind == "text").unwrap();
    assert!((o.x - 0.1).abs() < 0.01 && (o.y - 0.7).abs() < 0.01 && (o.w - 0.6).abs() < 0.01, "{o:?}");
    assert_eq!(s.bg, Some(0xFF20_3040_u32 as i32));
    assert_eq!(s.notes, "Speak slowly.\nThen demo.");
    assert_eq!(s.transition, 2);
    assert_eq!(deck.slides[0].transition, 1);

    back.set_transition(1, 0);
    back.set_background(1, None);
    back.set_notes(1, "Changed");
    let again = reopen(&mut back).deck().slides[1].clone();
    assert_eq!(again.transition, 0);
    assert_eq!(again.notes, "Changed");
}

#[test]
fn slide_operations() {
    let mut d = open("launch.odp");
    let n0 = d.deck().slides.len();
    d.duplicate(0);
    assert_eq!(d.deck().slides.len(), n0 + 1);
    d.move_slide(1, 0);
    d.delete(0);
    assert_eq!(d.deck().slides.len(), n0);
    for layout_id in layout::ALL {
        assert!(d.add_slide(0, layout_id as i32, &["T".into(), "S".into(), "B1\nB2".into()]), "layout {layout_id}");
    }
    let mut back = reopen(&mut d);
    assert_eq!(back.deck().slides.len(), n0 + layout::ALL.len());
    back.set_hidden(1, true);
    back.set_slide_numbers(true);
    assert!(back.caps().has_slide_numbers);
    let mut back = reopen(&mut back);
    assert!(back.deck().slides[1].hidden);
    assert!(back.caps().has_slide_numbers);
    back.set_slide_numbers(false);
    assert!(!reopen(&mut back).caps().has_slide_numbers);

    // backgrounds: gradient, picture, apply to all
    let grad = Fill::Linear { angle_deg: 45.0, stops: vec![(0.0, 0xFF11_2233), (1.0, 0xFF44_5566)] };
    back.set_background_fill(0, Some(&grad));
    assert!(back.set_background_picture(1, &png()));
    back.apply_background_to_all(0);
    let deck = reopen(&mut back).deck();
    assert!(deck.slides[0].shapes.iter().any(|sh| matches!(sh.look.as_ref().and_then(|l| l.fill.as_ref()), Some(Fill::Linear { .. }))), "gradient bg");
    assert!(deck.slides[2].shapes.iter().any(|sh| matches!(sh.look.as_ref().and_then(|l| l.fill.as_ref()), Some(Fill::Linear { .. }))), "bg on all");

    // theme + slide size
    let theme = theme::builtin()[1].clone();
    back.apply_theme(&theme);
    let mut back = reopen(&mut back);
    let read_theme = back.theme().expect("theme");
    assert_eq!(read_theme.colors.slots(), theme.colors.slots());
    let (ow, oh) = (back.deck().w_pt, back.deck().h_pt);
    back.set_slide_size(720.0, 540.0, 1);
    let deck = reopen(&mut back).deck();
    assert!((deck.w_pt - 720.0).abs() < 2.0 && (deck.h_pt - 540.0).abs() < 2.0, "{}x{} (was {ow}x{oh})", deck.w_pt, deck.h_pt);
}

#[test]
fn objects_shapes_and_groups() {
    let mut d = open("launch.odp");
    assert!(d.add_slide(0, layout::BLANK as i32, &[]));
    for kind in ["rect", "ellipse", "triangle", "star5"] {
        assert!(d.add_shape(1, kind, 0xFF44_72C4_u32 as i32), "{kind}");
    }
    assert!(d.add_picture(1, &png()));
    let line_id = d.add_line(1, "straightConnector1", 0xFF00_0000_u32 as i32, 0, 5).expect("line");
    let kinds: Vec<String> = d.objects(1).iter().map(|o| o.kind.clone()).collect();
    assert_eq!(kinds, ["rect", "ellipse", "triangle", "star5", "picture", "straightConnector1"]);
    let star = d.objects(1).into_iter().find(|o| o.kind == "star5").unwrap().id;
    d.order_objects(1, &[star], 3); // to the back
    let mut back = reopen(&mut d);
    let kinds: Vec<String> = back.objects(1).iter().map(|o| o.kind.clone()).collect();
    assert_eq!(kinds[0], "star5", "{kinds:?}");
    let rect = back.objects(1).into_iter().find(|o| o.kind == "rect").unwrap().id;
    back.order_objects(1, &[rect], 2); // to the front
    back.set_fill(1, rect, Some(0xFFC0_0000_u32 as i32));
    back.set_outline(1, rect, Some(0xFF00_8000_u32 as i32), 2.5);
    back.flip_object(1, rect, true);
    back.set_link(1, rect, Some("https://example.org/"));
    back.set_alt_text(1, rect, Some("A red rectangle"));
    let copy = back.duplicate_object(1, rect).expect("copy");
    assert_ne!(copy, rect);
    let mut back = reopen(&mut back);
    let rect_obj = back.objects(1).into_iter().find(|o| o.id == rect).unwrap();
    assert_eq!(rect_obj.color, Some(0xFFC0_0000_u32 as i32));
    assert_eq!(rect_obj.outline, Some(0xFF00_8000_u32 as i32));
    assert!(rect_obj.flip_h);
    assert_eq!(back.link_of(1, rect).as_deref(), Some("https://example.org/"));
    assert_eq!(back.alt_text_of(1, rect).as_deref(), Some("A red rectangle"));
    assert!(back.deck().slides[1].shapes.iter().any(|sh| sh.link.as_deref() == Some("https://example.org/")));
    back.set_link(1, rect, None);
    assert_eq!(back.link_of(1, rect), None);
    back.remove_object(1, copy);
    assert!(back.objects(1).iter().all(|o| o.id != copy));

    // shape look: gradient + dash + shadow + line ends
    let look = ShapeStyle {
        fill: Some(Fill::Radial { stops: vec![(0.0, 0xFFFF_FFFF), (1.0, 0xFF44_72C4)], center: (0.5, 0.5) }),
        line: Some(Line { color: Some(0xFF00_0000), width_pt: 1.5, dash: Dash::Dash, head: 1, tail: 5 }),
        shadow: Some(Shadow { color: 0x8080_8080, blur_pt: 4.0, dist_pt: 3.0, dir_deg: 45.0, ..Default::default() }),
        flip_h: false,
        flip_v: false,
        effects: None,
    };
    back.set_shape_style(1, rect, &look);
    let mut back = reopen(&mut back);
    let read_look = back.shape_style(1, rect).expect("look");
    assert!(matches!(read_look.fill, Some(Fill::Radial { .. })), "{read_look:?}");
    assert_eq!(read_look.line.as_ref().map(|l| l.dash), Some(Dash::Dash));
    assert!(read_look.shadow.is_some());
    let _ = line_id;

    // group / ungroup
    let objs = back.objects(1);
    let a = objs.iter().find(|o| o.kind == "ellipse").unwrap().id;
    let b = objs.iter().find(|o| o.kind == "triangle").unwrap().id;
    back.update_object(1, a, 0.1, 0.1, 0.2, 0.2, None);
    back.update_object(1, b, 0.5, 0.4, 0.2, 0.3, None);
    let g = back.group_objects(1, &[a, b]).expect("group");
    let mut back = reopen(&mut back);
    let go = back.objects(1).into_iter().find(|o| o.kind == "group").expect("group object");
    assert!((go.x - 0.1).abs() < 0.01 && (go.w - 0.6).abs() < 0.01, "{go:?}");
    back.update_object(1, go.id, 0.2, 0.2, 0.3, 0.3, None);
    let kids = back.ungroup_object(1, go.id);
    assert_eq!(kids.len(), 2);
    let _ = g;
}

#[test]
fn tables_charts_media_connectors() {
    let mut d = open("launch.odp");
    assert!(d.add_slide(0, layout::BLANK as i32, &[]));
    let table = d.add_table(1, 3, 3).expect("table");
    assert!(d.set_table(1, table, &[vec!["H1".into(), "H2".into(), "H3".into()], vec!["a".into(), "b".into(), "c".into()], vec!["d".into(), "e".into(), "f".into()]]));
    assert_eq!(d.table_cells(1, table).unwrap()[1], ["a", "b", "c"]);
    assert!(d.set_table_style(1, table, "green"));
    assert_eq!(d.table_style_of(1, table).as_deref(), Some("green"));
    assert!(d.merge_table_cells(1, table, 1, 0, 1, 1));
    assert!(d.table_has_merged_cells(1, table));
    let mut back = reopen(&mut d);
    assert_eq!(back.table_cells(1, table).unwrap()[1][0], "a\nb");
    assert!(back.split_table_cell(1, table, 1, 1));
    assert!(!back.table_has_merged_cells(1, table));

    let chart = back
        .add_chart(1, 0, &["Q1".into(), "Q2".into()], &[("Sales".into(), vec![3.0, 5.0]), ("Costs".into(), vec![1.0, 2.0])], "Results")
        .expect("chart");
    let read = back.chart_of(1, chart).expect("chart read");
    assert_eq!(read.title, "Results");
    assert_eq!(read.categories, ["Q1", "Q2"]);
    assert_eq!(read.series[0], ("Sales".to_string(), vec![3.0, 5.0]));
    assert!(back.update_chart(1, chart, &["A".into(), "B".into(), "C".into()], &[("Only".into(), vec![9.0, 8.0, 7.0])], "New"));
    let mut back = reopen(&mut back);
    let read = back.chart_of(1, chart).expect("chart after reopen");
    assert_eq!(read.title, "New");
    assert_eq!(read.series.len(), 1);
    assert_eq!(read.series[0].1, vec![9.0, 8.0, 7.0]);

    let audio = back.add_media(1, b"fake-mp3-bytes", "audio/mpeg", media::AUDIO, None, "clip.mp3").expect("audio");
    let video = back.add_media(1, b"fake-mp4-bytes", "video/mp4", media::VIDEO, Some(&png()), "movie.mp4").expect("video");
    assert_eq!(back.media_of(1, audio).map(|m| m.kind), Some(media::AUDIO));
    assert_eq!(back.media_of(1, video).map(|m| m.bytes), Some(b"fake-mp4-bytes".to_vec()));
    let mut back = reopen(&mut back);
    assert_eq!(back.media_of(1, audio).map(|m| m.mime), Some("audio/mpeg".to_string()));
    assert!(back.deck().slides[1].shapes.iter().any(|sh| sh.media.as_ref().map(|m| m.kind) == Some(media::VIDEO)));

    // connectors between two shapes follow them when they move
    assert!(back.add_shape(1, "rect", 0xFF44_72C4_u32 as i32));
    let a = back.objects(1).last().unwrap().id;
    back.update_object(1, a, 0.05, 0.4, 0.15, 0.2, None);
    assert!(back.add_shape(1, "ellipse", 0xFFED_7D31_u32 as i32));
    let b = back.objects(1).last().unwrap().id;
    back.update_object(1, b, 0.8, 0.4, 0.15, 0.2, None);
    let conn = back.connect_shapes(1, a, b, 1, 3, 0xFF00_0000_u32 as i32, "bentConnector3").expect("connector");
    let c = back.connector_of(1, conn).expect("connector read");
    assert_eq!((c.start_id, c.end_id), (Some(a), Some(b)));
    let before = back.objects(1).into_iter().find(|o| o.id == conn).unwrap();
    back.update_object(1, a, 0.05, 0.05, 0.15, 0.2, None);
    let after = back.objects(1).into_iter().find(|o| o.id == conn).unwrap();
    assert!(after.y < before.y, "connector rerouted: {before:?} -> {after:?}");
    let mut back = reopen(&mut back);
    assert_eq!(back.connector_of(1, conn).map(|c| c.start_id), Some(Some(a)));
    assert!(back.set_connector_ends(1, conn, Some(b), 3, Some(a), 1));
    assert_eq!(back.connector_of(1, conn).map(|c| c.start_id), Some(Some(b)));

    // picture crop / replace / alt
    assert!(back.add_picture(1, &png()));
    let pic = back.objects(1).last().unwrap().id;
    assert!(back.set_crop(1, pic, Some(SCrop { left: 0.1, top: 0.2, right: 0.1, bottom: 0.2 })));
    let crop = back.crop_of(1, pic).expect("crop");
    assert!((crop.left - 0.1).abs() < 0.02 && (crop.top - 0.2).abs() < 0.02, "{crop:?}");
    back.set_alt_text(1, pic, Some("poster"));
    assert!(back.replace_picture(1, pic, &png()));
    let mut back = reopen(&mut back);
    assert_eq!(back.alt_text_of(1, pic).as_deref(), Some("poster"));
    assert!(back.crop_of(1, pic).is_some());
}

#[test]
fn builds_anims_and_lists() {
    let mut d = open("launch.odp");
    assert!(d.add_slide(0, layout::CONTENT as i32, &["Title".into(), "".into(), "One\nTwo\nThree".into()]));
    let deck = d.deck();
    let keys: Vec<i32> = deck.slides[1].shapes.iter().filter_map(|sh| sh.key).collect();
    assert!(keys.len() >= 2);
    d.set_builds(1, &keys, &[effects::FLY_IN, effects::ZOOM]);
    let deck = reopen(&mut d).deck();
    let built: Vec<i32> = deck.slides[1].shapes.iter().map(|sh| sh.build).filter(|b| *b > 0).collect();
    assert_eq!(built.len(), keys.len(), "{built:?}");
    assert!(!deck.slides[1].anims.is_empty());

    // a full animation list and a rich transition
    let anims = vec![
        Anim::new(keys[0] as u32, EffectClass::Entrance, 0, Trigger::OnClick, 0, 0),
        Anim::new(keys[1] as u32, EffectClass::Emphasis, 2, Trigger::WithPrevious, 100, 800),
        Anim::new(keys[1] as u32, EffectClass::Exit, 0, Trigger::OnClick, 0, 0),
    ];
    d.set_anims(1, &anims);
    d.set_transition_fx(1, &Transition { kind: TransitionKind::Push, duration_ms: 1500, direction: Dir::Right, advance_after_ms: Some(5000) });
    let deck = reopen(&mut d).deck();
    assert_eq!(deck.slides[1].anims.len(), 3, "{:?}", deck.slides[1].anims);
    let fx = deck.slides[1].fx.expect("transition fx");
    assert_eq!(fx.kind, TransitionKind::Push);
    assert_eq!(fx.advance_after_ms, Some(5000));

    // list formatting: number, level, then none
    let line = d.deck().slides[1].shapes.iter().flat_map(|sh| &sh.lines).find(|l| l.words() == "Two").unwrap().clone();
    d.format_line(line.ref_id.unwrap(), &LineFmt { list: Some(2), level: Some(1), ..Default::default() });
    let deck = reopen(&mut d).deck();
    let two = deck.slides[1].shapes.iter().flat_map(|sh| &sh.lines).find(|l| l.words() == "Two").unwrap();
    assert!(two.numbered(), "numbered: {:?}", two.text);
    assert_eq!(two.level, 1);
    let line = d.deck().slides[1].shapes.iter().flat_map(|sh| &sh.lines).find(|l| l.words() == "Two").unwrap().clone();
    d.format_line(line.ref_id.unwrap(), &LineFmt { list: Some(0), ..Default::default() });
    let deck = reopen(&mut d).deck();
    let two = deck.slides[1].shapes.iter().flat_map(|sh| &sh.lines).find(|l| l.words() == "Two").unwrap();
    assert!(!two.bullet && !two.numbered(), "{two:?}");
}

#[test]
fn change_layout_keeps_words() {
    let mut d = open("launch.odp");
    assert!(d.add_slide(0, layout::CONTENT as i32, &["Head".into(), "".into(), "Alpha\nBeta".into()]));
    assert!(d.change_layout(1, layout::TWO_CONTENT as i32));
    assert!(d.change_layout(1, layout::PICTURE_CAPTION as i32));
    assert!(!d.change_layout(1, 99));
    let deck = reopen(&mut d).deck();
    let t = text(&Deck { slides: vec![deck.slides[1].clone()], ..deck.clone() });
    assert!(t.contains("Head") && t.contains("Alpha"), "{t}");
}

#[test]
fn write_deck_round_trip() {
    let mut title = SShape { x: 0.08, y: 0.3, w: 0.84, h: 0.2, center: true, ..Default::default() };
    title.lines = vec![SLine { text: "Written deck".into(), size_pt: 44.0, bold: true, align: 1, ..Default::default() }];
    title.alt_text = Some("the title".into());
    let mut shape = SShape {
        x: 0.1,
        y: 0.6,
        w: 0.3,
        h: 0.2,
        fill: Some(0xFF44_72C4_u32 as i32),
        line: Some(0xFF00_0000_u32 as i32),
        geom: "star5".into(),
        key: Some(1),
        ..Default::default()
    };
    shape.lines = vec![SLine::new("Star", 18.0)];
    let mut table = SShape { x: 0.5, y: 0.55, w: 0.4, h: 0.25, key: Some(2), ..Default::default() };
    table.table = Some(vec![vec!["A".into(), "B".into()], vec!["1".into(), "2".into()]]);
    let mut chart = SShape { x: 0.1, y: 0.1, w: 0.5, h: 0.4, key: Some(0), ..Default::default() };
    chart.chart = Some(SChart { kind: 3, categories: vec!["x".into(), "y".into()], series: vec![("S".into(), vec![1.0, 2.0])], title: "Pie".into(), look: None });
    let mut media_shape = SShape { x: 0.7, y: 0.1, w: 0.2, h: 0.2, ..Default::default() };
    media_shape.media = Some(SMedia { kind: media::AUDIO, mime: "audio/mpeg".into(), bytes: b"mp3".to_vec(), poster: None, name: "a.mp3".into() });
    let mut conn = SShape { x: 0.4, y: 0.65, w: 0.1, h: 0.05, geom: "bentConnector3".into(), line: Some(0xFF00_0000_u32 as i32), ..Default::default() };
    conn.connector = Some(SConnector { start_id: Some(1), start_side: 1, end_id: Some(2), end_side: 3 });
    let deck = Deck {
        slides: vec![
            SlideM { shapes: vec![title, shape, table], bg: Some(0xFFF2_F2F2_u32 as i32), notes: "hello notes".into(), ..Default::default() },
            SlideM { shapes: vec![chart, media_shape, conn], hidden: true, ..Default::default() },
        ],
        w_pt: 960.0,
        h_pt: 540.0,
    };
    let bytes = write_deck(&deck);
    let back = read(&bytes).unwrap();
    assert_eq!(back.slides.len(), 2);
    assert!((back.w_pt - 960.0).abs() < 2.0);
    let t = text(&back);
    assert!(t.contains("Written deck") && t.contains("Star") && t.contains("Pie"), "{t}");
    assert_eq!(back.slides[0].bg, Some(0xFFF2_F2F2_u32 as i32));
    assert_eq!(back.slides[0].notes, "hello notes");
    assert!(back.slides[1].hidden);
    assert!(back.slides[0].shapes.iter().any(|sh| sh.table.as_ref().map(|t| t[1][0].as_str()) == Some("1")));
    assert!(back.slides[1].shapes.iter().any(|sh| sh.media.as_ref().map(|m| m.kind) == Some(media::AUDIO)));
    // and the editor reopens it like any other .odp
    let mut doc = OdpDoc::from_bytes(&bytes).unwrap();
    assert!(!doc.objects(0).is_empty());
    assert!(doc.add_text_box(0, "more"));
    assert!(text(&reopen(&mut doc).deck()).contains("more"));
}

#[test]
fn edges_do_not_panic() {
    let mut d = open("launch.odp");
    for _ in 0..d.deck().slides.len() + 2 {
        d.delete(0);
    }
    d.move_slide(0, 5);
    d.move_slide(-1, 0);
    d.duplicate(3);
    d.set_notes(0, "x\u{1} <b> & 👩‍💻");
    d.set_notes(9, "x");
    assert!(d.add_text_box(0, "x\u{1} <b> & 👩‍💻"));
    assert!(!d.add_text_box(9, "x"));
    d.set_transition(9, 1);
    assert!(d.add_slide(50, layout::TITLE as i32, &["t <&>".into(), "s".into(), "b".into()]));
    let count = d.deck().slides.len();
    assert!(count >= 1);
    assert_eq!(read(&d.write()).unwrap().slides.len(), count);

    assert!(read(b"not a package").is_err());
    assert!(OdpDoc::from_bytes(b"<html/>").is_err());
    let mut invalid = OdpDoc::new(vec![("content.xml".into(), b"<x/>".to_vec())]);
    assert_eq!(invalid.deck().slides.len(), 1);
    assert!(!invalid.write().is_empty());
}

#[test]
fn libreoffice_opens_written_and_edited() {
    if std::process::Command::new("soffice").arg("--version").output().map(|o| !o.status.success()).unwrap_or(true) {
        return; // no LibreOffice here
    }
    let dir = std::env::temp_dir().join(format!("voffice-odp-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut d = open("launch.odp");
    assert!(d.add_slide(0, layout::CONTENT as i32, &["LO check".into(), "".into(), "One\nTwo".into()]));
    let _ = d.add_table(1, 2, 2);
    let _ = d.add_chart(1, 0, &["A".into()], &[("S".into(), vec![1.0])], "T");
    std::fs::write(dir.join("edited.odp"), d.write()).unwrap();
    std::fs::write(dir.join("written.odp"), write_deck(&d.deck())).unwrap();
    for name in ["edited.odp", "written.odp"] {
        let out = std::process::Command::new("soffice")
            .arg(format!("-env:UserInstallation=file://{}", dir.join("profile").display()))
            .args(["--headless", "--convert-to", "pdf", "--outdir"])
            .arg(&dir)
            .arg(dir.join(name))
            .output()
            .expect("soffice runs");
        assert!(out.status.success(), "{name}: {}", String::from_utf8_lossy(&out.stderr));
        let pdf = dir.join(name.replace(".odp", ".pdf"));
        assert!(std::fs::metadata(&pdf).map(|m| m.len() > 0).unwrap_or(false), "{name} pdf");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
