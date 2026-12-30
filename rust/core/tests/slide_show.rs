//! The slide show over time: the timing that PowerPoint and LibreOffice write is read from whole files, and the look of each shape and
//! each paragraph is checked at many moments, not only that the timing is there.

use documents_core::slides::fx::{self, Anim, EffectClass, ShapeState, Timeline, TransitionKind, Trigger};
use documents_core::slides::model::{read_entries, set_entry, write_entries, DeckEditor, Entries, SlideM};
use documents_core::slides::{odp, pptx};

const END: u32 = u32::MAX;

fn corpus(name: &str) -> Entries {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/corpus").join(name);
    read_entries(&std::fs::read(path).unwrap()).unwrap()
}

// ------------------------------------------------------------------------------------------------ files as PowerPoint writes them

fn target(id: u32, para: Option<(u16, u16)>) -> String {
    match para {
        None => format!("<p:tgtEl><p:spTgt spid=\"{id}\"/></p:tgtEl>"),
        Some((a, b)) => format!("<p:tgtEl><p:spTgt spid=\"{id}\"><p:txEl><p:pRg st=\"{a}\" end=\"{b}\"/></p:txEl></p:spTgt></p:tgtEl>"),
    }
}

fn show(t: &str) -> String {
    format!("<p:set><p:cBhvr><p:cTn id=\"9\" dur=\"1\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst></p:cTn>{t}<p:attrNameLst><p:attrName>style.visibility</p:attrName></p:attrNameLst></p:cBhvr><p:to><p:strVal val=\"visible\"/></p:to></p:set>")
}

fn filter(t: &str, dir: &str, f: &str, ms: u32) -> String {
    format!("<p:animEffect transition=\"{dir}\" filter=\"{f}\"><p:cBhvr><p:cTn id=\"9\" dur=\"{ms}\"/>{t}</p:cBhvr></p:animEffect>")
}

/// One effect: preset class, id and sub-type, node type, delay, more attributes of its p:cTn, and its behaviours.
fn effect(class: &str, id: u32, sub: u32, node: &str, delay: u32, more: &str, body: &str) -> (bool, String) {
    let xml = format!(
        "<p:par><p:cTn id=\"9\" presetID=\"{id}\" presetClass=\"{class}\" presetSubtype=\"{sub}\" fill=\"hold\" grpId=\"0\" nodeType=\"{node}\"{more}><p:stCondLst><p:cond delay=\"{delay}\"/></p:stCondLst><p:childTnLst>{body}</p:childTnLst></p:cTn></p:par>"
    );
    (node == "clickEffect", xml)
}

fn fade_in(id: u32, node: &str, para: Option<(u16, u16)>) -> (bool, String) {
    let t = target(id, para);
    effect("entr", 10, 0, node, 0, "", &(show(&t) + &filter(&t, "in", "fade", 500)))
}

fn timing(effects: &[(bool, String)]) -> String {
    let mut clicks: Vec<String> = Vec::new();
    for (i, (click, xml)) in effects.iter().enumerate() {
        if *click || i == 0 {
            clicks.push(String::new());
        }
        *clicks.last_mut().unwrap() += xml;
    }
    let main: String = clicks
        .iter()
        .map(|c| format!("<p:par><p:cTn id=\"9\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\"/></p:stCondLst><p:childTnLst><p:par><p:cTn id=\"9\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>{c}</p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>"))
        .collect();
    format!("<p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" restart=\"never\" nodeType=\"tmRoot\"><p:childTnLst><p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst>{main}</p:childTnLst></p:cTn></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>")
}

fn shape(id: u32, paras: &[&str]) -> String {
    let text: String = paras.iter().map(|t| if t.is_empty() { "<a:p/>".into() } else { format!("<a:p><a:r><a:rPr lang=\"en-US\"/><a:t>{t}</a:t></a:r></a:p>") }).collect();
    format!("<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"S{id}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"914400\" y=\"914400\"/><a:ext cx=\"3000000\" cy=\"2000000\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr/><a:lstStyle/>{text}</p:txBody></p:sp>")
}

fn deck(shapes: &str, transition: &str, effects: &[(bool, String)]) -> pptx::PptxDoc {
    let mut e = corpus("launch.pptx");
    let xml = format!(
        "<p:sld xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{shapes}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>{transition}{}</p:sld>",
        timing(effects)
    );
    set_entry(&mut e, "ppt/slides/slide1.xml", xml.into_bytes());
    pptx::PptxDoc::new(e)
}

fn line(s: &SlideM) -> Timeline {
    let keys: Vec<u32> = s.shapes.iter().filter_map(|s| s.key).map(|k| k as u32).collect();
    Timeline::new(&s.anims, &keys)
}

fn at(l: &Timeline, key: u32, para: Option<u16>, click: u32, t: u32) -> ShapeState {
    let all = l.state_at(click, t);
    *all.iter().find(|s| s.key == key && s.para == para).unwrap_or_else(|| panic!("no state for {key} {para:?} in {all:?}"))
}

/// Not seen, on its way, or fully there.
fn seen(s: ShapeState) -> &'static str {
    match s {
        s if !s.visible || s.opacity <= 0.0 => "hidden",
        s if s.opacity < 1.0 => "moving",
        _ => "there",
    }
}

// ----------------------------------------------------------------------------------------------------------------- text by paragraph

#[test]
fn each_paragraph_comes_in_on_its_own_click() {
    let mut d = deck(&shape(4, &["One", "", "Three", "Four"]), "", &[fade_in(4, "clickEffect", Some((0, 0))), fade_in(4, "clickEffect", Some((2, 3)))]);
    let s = &d.deck().slides[0];
    // The number of a line is that of its paragraph in the file, also when empty ones are left out.
    assert_eq!(s.shapes.last().unwrap().lines.iter().map(|l| (l.text.as_str(), l.at)).collect::<Vec<_>>(), [("One", 0), ("Three", 2), ("Four", 3)]);
    let l = line(s);
    assert_eq!(l.clicks(), 2);
    let row = |click, t| [None, Some(0), Some(2), Some(3)].map(|p| seen(at(&l, 4, p, click, t)));
    assert_eq!(row(0, END), ["there", "hidden", "hidden", "hidden"], "the box itself has no effect");
    assert_eq!(row(1, 250), ["there", "moving", "hidden", "hidden"]);
    assert_eq!(row(1, END), ["there", "there", "hidden", "hidden"]);
    assert_eq!(row(2, 250), ["there", "there", "moving", "moving"], "the first paragraph does not start again");
    assert_eq!(row(2, END), ["there"; 4]);
}

#[test]
fn a_box_and_its_paragraphs_move_together() {
    let mut fx = vec![fade_in(4, "clickEffect", None), fade_in(4, "withEffect", Some((0, 0))), fade_in(4, "clickEffect", Some((1, 1)))];
    let t = target(4, None);
    fx.push(effect("exit", 10, 0, "clickEffect", 0, "", &filter(&t, "out", "fade", 500)));
    let mut d = deck(&shape(4, &["One", "Two"]), "", &fx);
    let l = line(&d.deck().slides[0]);
    assert_eq!(seen(at(&l, 4, None, 0, END)), "hidden");
    assert_eq!([None, Some(0), Some(1)].map(|p| seen(at(&l, 4, p, 1, END))), ["there", "there", "hidden"]);
    assert_eq!([None, Some(0), Some(1)].map(|p| seen(at(&l, 4, p, 3, END))), ["hidden"; 3], "the text leaves with its box");
}

#[test]
fn paragraphs_stay_after_an_edit_of_the_animations() {
    let mut d = deck(&(shape(4, &["One", "Two"]) + &shape(5, &["Other"])), "", &[fade_in(4, "clickEffect", Some((0, 0))), fade_in(4, "clickEffect", Some((1, 1)))]);
    let mut anims = d.deck().slides[0].anims.clone();
    anims.push(Anim::new(5, EffectClass::Entrance, fx::entrance::FADE, Trigger::OnClick, 0, 0));
    d.set_anims(0, &anims);
    let bytes = d.write();
    let mut back = pptx::PptxDoc::from_bytes(&bytes).unwrap();
    assert_eq!(back.deck().slides[0].anims, anims);
    let slide = String::from_utf8(read_entries(&bytes).unwrap().into_iter().find(|e| e.0 == "ppt/slides/slide1.xml").unwrap().1).unwrap();
    assert!(slide.contains("<p:pRg st=\"1\" end=\"1\"/>") && slide.contains("build=\"p\""), "{slide}");
}

#[test]
fn the_parts_of_a_chart_do_not_start_it_again() {
    // A chart that comes in by series: the target of each step is a part of the chart.
    let part = |n: u32| {
        let t = format!("<p:tgtEl><p:spTgt spid=\"4\"><p:graphicEl><a:chart seriesIdx=\"{n}\" categoryIdx=\"-3\" bldStep=\"series\"/></p:graphicEl></p:spTgt></p:tgtEl>");
        effect("entr", 10, 0, "clickEffect", 0, "", &(show(&t) + &filter(&t, "in", "fade", 500)))
    };
    let mut d = deck(&shape(4, &[]), "", &[part(0), part(1)]);
    let l = line(&d.deck().slides[0]);
    assert_eq!(l.clicks(), 2);
    assert_eq!([(0, END), (1, 250), (1, END), (2, 0), (2, 250), (2, END)].map(|(c, t)| seen(at(&l, 4, None, c, t))), ["hidden", "moving", "there", "there", "there", "there"]);
}

// ---------------------------------------------------------------------------------------------------- side, size, repeats, curves

#[test]
fn effects_come_from_the_side_that_the_file_names() {
    for (sub, dx, dy) in [(1, 0.0, -1.0), (2, 1.0, 0.0), (4, 0.0, 1.0), (8, -1.0, 0.0), (3, 1.0, -1.0), (12, -1.0, 1.0)] {
        let t = target(4, None);
        let mut d = deck(&shape(4, &[]), "", &[effect("entr", 2, sub, "clickEffect", 0, "", &(show(&t) + &filter(&t, "in", "fade", 1000))), effect("exit", 2, sub, "clickEffect", 0, "", &filter(&t, "out", "fade", 1000))]);
        let l = line(&d.deck().slides[0]);
        let (a, b) = (at(&l, 4, None, 1, 0), at(&l, 4, None, 2, 999));
        assert!((a.dx - dx).abs() < 0.01 && (a.dy - dy).abs() < 0.01, "in from side {sub}: {a:?}");
        assert!((b.dx - dx).abs() < 0.01 && (b.dy - dy).abs() < 0.01, "out to side {sub}: {b:?}");
    }
}

#[test]
fn a_wipe_a_split_and_a_wheel_uncover_the_shape() {
    let l = |id, sub, class: &str| {
        let t = target(4, None);
        let mut d = deck(&shape(4, &[]), "", &[effect(class, id, sub, "clickEffect", 0, "", &(show(&t) + &filter(&t, "in", "x", 1000)))]);
        line(&d.deck().slides[0])
    };
    let half = |id, sub| at(&l(id, sub, "entr"), 4, None, 1, 500);
    let near = |a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)| (a.0 - b.0).abs() + (a.1 - b.1).abs() + (a.2 - b.2).abs() + (a.3 - b.3).abs() < 0.01;
    for (id, sub, clip) in [(22, 8, (0.0, 0.0, 0.5, 1.0)), (22, 2, (0.5, 0.0, 1.0, 1.0)), (22, 1, (0.0, 0.0, 1.0, 0.5)), (22, 4, (0.0, 0.5, 1.0, 1.0)), (16, 37, (0.25, 0.0, 0.75, 1.0)), (16, 42, (0.0, 0.25, 1.0, 0.75))] {
        let s = half(id, sub);
        assert!(s.visible && s.opacity == 1.0 && near(s.clip, clip), "{id} {sub}: {s:?}");
    }
    let w = half(21, 1);
    assert!((w.wedge - 0.5).abs() < 0.01 && w.opacity == 1.0, "{w:?}");
    // At the end all of the shape is there; an exit goes the other way and ends with nothing.
    let l = l(22, 8, "exit");
    assert!(near(at(&l, 4, None, 1, 500).clip, (0.5, 0.0, 1.0, 1.0)), "{:?}", at(&l, 4, None, 1, 500));
    assert!(!at(&l, 4, None, 1, END).visible && near(at(&l, 4, None, 0, 0).clip, (0.0, 0.0, 1.0, 1.0)));
}

#[test]
fn emphasis_takes_the_amount_of_the_file_and_keeps_it() {
    let t = target(4, None);
    let body = |x: &str| x.replace("TGT", &t);
    let mut d = deck(&shape(4, &[]), "", &[
        effect("emph", 6, 0, "clickEffect", 0, "", &body("<p:animScale><p:cBhvr><p:cTn id=\"9\" dur=\"2000\" fill=\"hold\"/>TGT</p:cBhvr><p:by x=\"50000\" y=\"50000\"/></p:animScale>")),
        effect("emph", 8, 0, "clickEffect", 0, "", &body("<p:animRot by=\"-5400000\"><p:cBhvr><p:cTn id=\"9\" dur=\"2000\" fill=\"hold\"/>TGT</p:cBhvr></p:animRot>")),
        effect("emph", 9, 0, "clickEffect", 0, "", &body("<p:set><p:cBhvr><p:cTn id=\"9\" dur=\"2000\"/>TGT<p:attrNameLst><p:attrName>style.opacity</p:attrName></p:attrNameLst></p:cBhvr><p:to><p:strVal val=\"0.25\"/></p:to></p:set>")),
    ]);
    let deck = d.deck();
    let l = line(&deck.slides[0]);
    assert!((at(&l, 4, None, 1, END).scale - 0.5).abs() < 1e-3);
    let turned = at(&l, 4, None, 2, END);
    assert!((turned.rotation_deg + 90.0).abs() < 1e-3 && (turned.scale - 0.5).abs() < 1e-3, "{turned:?}");
    assert!((at(&l, 4, None, 3, END).opacity - 0.25).abs() < 1e-3);
    // And after a save.
    let anims = deck.slides[0].anims.clone();
    d.set_anims(0, &anims);
    assert_eq!(pptx::PptxDoc::from_bytes(&d.write()).unwrap().deck().slides[0].anims, anims);
}

#[test]
fn repeats_and_reverse_play_again_and_again() {
    let t = target(4, None);
    let grow = format!("<p:animScale><p:cBhvr><p:cTn id=\"9\" dur=\"1000\" fill=\"hold\"/>{t}</p:cBhvr><p:by x=\"200000\" y=\"200000\"/></p:animScale>");
    let read = |more: &str| {
        let mut d = deck(&shape(4, &[]), "", &[effect("emph", 6, 0, "clickEffect", 0, more, &grow), fade_in(5, "clickEffect", None)]);
        d.deck().slides[0].clone()
    };
    let l = line(&read(" repeatCount=\"3000\""));
    assert_eq!(l.click_duration_ms(1), 3000);
    let scale = |l: &Timeline, t| at(l, 4, None, 1, t).scale;
    assert!(scale(&l, 950) > 1.9 && scale(&l, 1050) < 1.1 && scale(&l, 2950) > 1.9 && scale(&l, END) == 2.0);
    let l = line(&read(" repeatCount=\"2000\" autoRev=\"1\""));
    assert_eq!(l.click_duration_ms(1), 4000);
    assert!(scale(&l, 1000) > 1.99 && scale(&l, 1950) < 1.05 && scale(&l, 3000) > 1.99 && scale(&l, END) == 1.0);
    let s = read(" repeatCount=\"indefinite\"");
    let l = line(&s);
    assert!(l.runs_on(1) && !l.runs_on(0), "it has no end");
    assert_eq!(l.click_duration_ms(1), 1000, "what waits for it waits for one time");
    assert!(scale(&l, 100_950) > 1.9 && scale(&l, 101_050) < 1.1);
    assert!(l.runs_on(2), "and it goes on after the next click");
    let mut d = deck(&shape(4, &[]), "", &[effect("emph", 6, 0, "clickEffect", 0, " repeatCount=\"indefinite\" autoRev=\"1\"", &grow)]);
    let anims = d.deck().slides[0].anims.clone();
    d.set_anims(0, &anims);
    assert_eq!(pptx::PptxDoc::from_bytes(&d.write()).unwrap().deck().slides[0].anims, anims);
}

const CIRCLE: &str = "M 0 0 C 0.069 0 0.125 0.056 0.125 0.125 C 0.125 0.194 0.069 0.25 0 0.25 C -0.069 0.25 -0.125 0.194 -0.125 0.125 C -0.125 0.056 -0.069 0 0 0 Z";

fn along(path: &str) -> (bool, String) {
    let t = target(4, None);
    effect("path", 1, 0, "clickEffect", 0, "", &format!("<p:animMotion origin=\"layout\" path=\"{path}\" pathEditMode=\"relative\" ptsTypes=\"\"><p:cBhvr><p:cTn id=\"9\" dur=\"1000\" fill=\"hold\"/>{t}</p:cBhvr></p:animMotion>"))
}

#[test]
fn a_curved_path_is_a_curve() {
    let mut d = deck(&shape(4, &[]), "", &[along(CIRCLE)]);
    for saved in [false, true] {
        let deck = d.deck();
        let l = line(&deck.slides[0]);
        for t in (0..=1000).step_by(50) {
            let s = at(&l, 4, None, 1, t);
            let r = (s.dx.powi(2) + (s.dy - 0.125).powi(2)).sqrt();
            assert!((r - 0.125).abs() < 0.003, "saved {saved}, {t} ms: {s:?} is {r} from the middle");
        }
        let anims = deck.slides[0].anims.clone();
        d.set_anims(0, &anims);
        d = pptx::PptxDoc::from_bytes(&d.write()).unwrap();
    }
    // PowerPoint knows only M, L, C, Z and E in a path.
    for e in 0..fx::effect_count(EffectClass::Motion) {
        let p = Anim::new(4, EffectClass::Motion, e, Trigger::OnClick, 0, 0).motion_path().to_pptx_path();
        assert!(p.chars().all(|c| !c.is_alphabetic() || "MLCZE".contains(c)), "{p}");
    }
}

#[test]
fn a_second_path_goes_on_from_the_first_and_an_exit_stays_there() {
    let t = target(4, None);
    let mut d = deck(&shape(4, &[]), "", &[along("M 0 0 L 0.25 0 E"), along("M 0.25 0 L 0.25 0.25 E"), effect("exit", 10, 0, "clickEffect", 0, "", &filter(&t, "out", "fade", 500))]);
    let l = line(&d.deck().slides[0]);
    let place = |c, t| { let s = at(&l, 4, None, c, t); ((s.dx * 100.0).round(), (s.dy * 100.0).round()) };
    assert_eq!([place(1, END), place(2, 0), place(2, END), place(3, 250)], [(25.0, 0.0), (25.0, 0.0), (25.0, 25.0), (25.0, 25.0)]);
}

#[test]
fn a_calm_show_fades_and_does_not_move() {
    let t = target(4, None);
    let mut d = deck(&shape(4, &[]), "", &[effect("entr", 2, 8, "clickEffect", 0, "", &(show(&t) + &filter(&t, "in", "fade", 1000))), along("M 0 0 L 0.25 0 E"), effect("exit", 22, 8, "clickEffect", 0, "", &filter(&t, "out", "wipe(left)", 1000))]);
    let l = Timeline::new(&fx::calm(&d.deck().slides[0].anims), &[4]);
    assert_eq!(l.clicks(), 3);
    assert_eq!([seen(at(&l, 4, None, 0, END)), seen(at(&l, 4, None, 1, 250)), seen(at(&l, 4, None, 1, END)), seen(at(&l, 4, None, 3, 250)), seen(at(&l, 4, None, 3, END))], ["hidden", "moving", "there", "moving", "hidden"]);
    let mut places: Vec<i32> = (0..=20).flat_map(|i| (1..=3).map(move |c| (c, i * 50))).map(|(c, t)| (at(&l, 4, None, c, t).dx * 100.0).round() as i32).collect();
    places.sort();
    places.dedup();
    assert_eq!(places, [0, 25], "it is at the start or at the end of its path, and nowhere between");
}

#[test]
fn nothing_has_started_while_the_slide_comes_in() {
    let t = target(4, None);
    let mut d = deck(&(shape(4, &[]) + &shape(5, &[])), "", &[effect("entr", 1, 0, "withEffect", 0, "", &show(&t)), effect("exit", 1, 0, "withEffect", 0, "", &show(&target(5, None)))]);
    let l = line(&d.deck().slides[0]);
    let first = l.state_before();
    assert_eq!(first.iter().filter(|s| s.key > 3).map(|s| (s.key, seen(*s))).collect::<Vec<_>>(), [(4, "hidden"), (5, "there")]);
    assert_eq!([4, 5].map(|k| seen(at(&l, k, None, 0, 0))), ["there", "hidden"]);
}

// ------------------------------------------------------------------------------------------------------------------ transitions

#[test]
fn a_transition_with_only_a_sound_is_none() {
    let mut d = deck(&shape(4, &[]), "<p:transition spd=\"slow\"><p:sndAc><p:stSnd><p:snd r:embed=\"rId9\" name=\"a.wav\"/></p:stSnd></p:sndAc></p:transition>", &[]);
    assert_eq!(d.deck().slides[0].fx.map_or(TransitionKind::None, |f| f.kind), TransitionKind::None);
}

#[test]
fn every_transition_starts_with_the_old_slide_and_ends_with_the_new_one() {
    for kind in TransitionKind::ALL {
        for dir in [fx::Dir::Left, fx::Dir::Right, fx::Dir::Up, fx::Dir::Down] {
            let shown = |l: fx::Layer| {
                let w = (l.clip.2.min(1.0 - l.dx) - l.clip.0.max(-l.dx)).max(0.0);
                let h = (l.clip.3.min(1.0 - l.dy) - l.clip.1.max(-l.dy)).max(0.0);
                l.opacity * w * h
            };
            let (old, new) = fx::transition_frame(kind, dir, 0.0);
            let (end_old, end_new) = fx::transition_frame(kind, dir, 1.0);
            let top = fx::incoming_on_top(kind, dir);
            assert!(shown(old) > 0.99 && (!top || shown(new) < 0.01), "{kind:?} {dir:?} starts with {old:?} {new:?}");
            assert!(shown(end_new) > 0.99 && shown(end_old) < 0.01, "{kind:?} {dir:?} ends with {end_old:?} {end_new:?}");
        }
    }
}

// -------------------------------------------------------------------------------------------------- files as LibreOffice writes them

/// The launch deck with this text frame as the last thing on its first page, and these effects (preset class, id, sub-type, node type,
/// more attributes, target).
fn odp_deck(effects: &str) -> odp::OdpDoc {
    let mut e = corpus("launch.odp");
    let i = e.iter().position(|p| p.0 == "content.xml").unwrap();
    let xml = String::from_utf8(e[i].1.clone()).unwrap();
    let frame = "<draw:frame xml:id=\"box\" draw:id=\"box\" svg:width=\"10cm\" svg:height=\"5cm\" svg:x=\"2cm\" svg:y=\"2cm\"><draw:text-box><text:p xml:id=\"p1\">One</text:p><text:list><text:list-item><text:p xml:id=\"p2\">Two</text:p></text:list-item></text:list></draw:text-box></draw:frame>";
    let anim = format!("<anim:par xmlns:anim=\"urn:oasis:names:tc:opendocument:xmlns:animation:1.0\" xmlns:smil=\"urn:oasis:names:tc:opendocument:xmlns:smil-compatible:1.0\" presentation:node-type=\"timing-root\"><anim:seq presentation:node-type=\"main-sequence\">{effects}</anim:seq></anim:par>");
    let end = xml.find("</draw:page>").unwrap();
    let at = xml[..end].find("<presentation:notes").unwrap_or(end);
    e[i].1 = format!("{}{frame}{anim}{}", &xml[..at], &xml[at..]).into_bytes();
    odp::OdpDoc::from_bytes(&write_entries(&e, true)).unwrap()
}

fn odp_effect(tag: &str, id: &str, sub: &str, more: &str, target: &str) -> String {
    format!(
        "<anim:par smil:begin=\"next\"><anim:par smil:begin=\"0s\"><anim:{tag} smil:begin=\"0s\" smil:fill=\"hold\" presentation:node-type=\"on-click\" presentation:preset-class=\"entrance\" presentation:preset-id=\"{id}\" presentation:preset-sub-type=\"{sub}\"{more}>\
         <anim:set smil:begin=\"0s\" smil:dur=\"0.001s\" smil:fill=\"hold\" smil:targetElement=\"{target}\" anim:sub-item=\"text\" smil:attributeName=\"visibility\" smil:to=\"visible\"/>\
         <anim:transitionFilter smil:dur=\"0.5s\" smil:targetElement=\"{target}\" smil:type=\"fade\" smil:subtype=\"crossfade\"/></anim:{tag}></anim:par></anim:par>"
    )
}

#[test]
fn odp_paragraphs_come_in_one_by_one() {
    let mut d = odp_deck(&(odp_effect("par", "ooo-entrance-fade-in", "", "", "p1") + &odp_effect("par", "ooo-entrance-fade-in", "", "", "p2")));
    for saved in [false, true] {
        let deck = d.deck();
        let s = &deck.slides[0];
        let key = s.shapes.iter().rev().find(|s| s.lines.iter().any(|l| l.text.contains("Two"))).unwrap().key.unwrap() as u32;
        let l = line(s);
        assert_eq!(l.clicks(), 2, "saved {saved}");
        let row = |click, t| [Some(0), Some(1)].map(|p| seen(at(&l, key, p, click, t)));
        assert_eq!([row(0, END), row(1, 250), row(1, END), row(2, 250), row(2, END)], [["hidden", "hidden"], ["moving", "hidden"], ["there", "hidden"], ["there", "moving"], ["there", "there"]], "saved {saved}");
        let anims = s.anims.clone();
        d.set_anims(0, &anims);
        d = odp::OdpDoc::from_bytes(&d.write()).unwrap();
    }
}

#[test]
fn odp_sides_repeats_and_letters_are_read() {
    let mut d = odp_deck(&(odp_effect("par", "ooo-entrance-fly-in", "from-left", " smil:repeatCount=\"3\"", "box") + &odp_effect("iterate", "ooo-entrance-fade-in", "", " anim:iterate-type=\"by-letter\" anim:iterate-interval=\"0.05s\"", "box")));
    for saved in [false, true] {
        let deck = d.deck();
        let s = &deck.slides[0];
        let l = line(s);
        assert_eq!(l.clicks(), 2, "text by letter is an effect too (saved {saved})");
        let key = s.anims[0].key;
        assert!((at(&l, key, None, 1, 0).dx + 1.0).abs() < 0.01, "saved {saved}: {:?}", at(&l, key, None, 1, 0));
        assert_eq!(l.click_duration_ms(1), 1500, "saved {saved}");
        let anims = s.anims.clone();
        d.set_anims(0, &anims);
        d = odp::OdpDoc::from_bytes(&d.write()).unwrap();
    }
}

#[test]
fn effects_that_this_app_shows_as_another_one_keep_a_good_side() {
    // Blinds and random bars are horizontal (10) or vertical (5): these are not sides of a wipe.
    let t = target(4, None);
    for (preset, sub) in [(3, 10), (3, 5), (14, 10), (14, 5), (18, 12), (22, 5), (2, 48), (16, 5)] {
        let body = show(&t) + &filter(&t, "in", "blinds(horizontal)", 500);
        let mut d = deck(&shape(4, &[]), "", &[effect("entr", preset, sub, "clickEffect", 0, "", &body)]);
        assert_eq!(d.deck().slides[0].anims[0].sub, 0, "preset {preset} sub-type {sub}");
    }
}

#[test]
fn odp_and_pptx_show_the_same_effect_for_the_same_preset() {
    // LibreOffice's name, PowerPoint's number.
    for (name, ppt) in [("random-bars", 14), ("venetian-blinds", 3), ("diagonal-squares", 18), ("peek-in", 12), ("rise-up", 37), ("fly-in-slow", 7), ("compress", 50), ("expand", 55), ("magnify", 51), ("ascend", 42), ("descend", 47)] {
        assert_eq!(fx::effect_from_odf(EffectClass::Entrance, &format!("ooo-entrance-{name}")), fx::effect_from_pptx(EffectClass::Entrance, ppt), "{name}");
    }
    for (name, ppt) in [("random-bars", 14), ("venetian-blinds", 3), ("diagonal-squares", 18), ("peek-out", 12), ("sink-down", 37), ("crawl-out", 7), ("collapse", 50), ("contract", 55), ("magnify", 51), ("ascend", 42), ("descend", 47)] {
        assert_eq!(fx::effect_from_odf(EffectClass::Exit, &format!("ooo-exit-{name}")), fx::effect_from_pptx(EffectClass::Exit, ppt), "{name}");
    }
    assert_eq!(fx::effect_from_odf(EffectClass::Entrance, "ooo-entrance-peek-in"), fx::entrance::WIPE);
    assert_eq!(fx::effect_from_odf(EffectClass::Exit, "ooo-exit-sink-down"), fx::exit::FLY_OUT);
}

#[test]
fn odp_exits_leave_by_the_side_that_the_file_names() {
    let exit = |id: &str, sub: &str| odp_effect("par", id, sub, "", "box").replace("\"entrance\"", "\"exit\"").replace("\"visible\"", "\"hidden\"");
    for (name, (x, y)) in [("to-left", (-1.0, 0.0)), ("to-right", (1.0, 0.0)), ("to-top", (0.0, -1.0)), ("to-bottom", (0.0, 1.0)), ("to-top-right", (1.0, -1.0)), ("to-bottom-left", (-1.0, 1.0))] {
        let mut d = odp_deck(&exit("ooo-exit-fly-out", name));
        for saved in [false, true] {
            let deck = d.deck();
            let s = &deck.slides[0];
            let end = at(&line(s), s.anims[0].key, None, 1, 499);
            assert!((end.dx - x).abs() < 0.05 && (end.dy - y).abs() < 0.05, "{name}, saved {saved}: {end:?}");
            let anims = s.anims.clone();
            d.set_anims(0, &anims);
            let bytes = d.write();
            assert!(xml_of(&bytes).contains(&format!("presentation:preset-sub-type=\"{name}\"")), "LibreOffice's own name for the side ({name}, saved {saved})");
            d = odp::OdpDoc::from_bytes(&bytes).unwrap();
        }
    }
}

fn xml_of(odp: &[u8]) -> String {
    String::from_utf8(read_entries(odp).unwrap().into_iter().find(|p| p.0 == "content.xml").unwrap().1).unwrap()
}

#[test]
fn odp_grow_by_a_part_adds_to_the_size() {
    // LibreOffice writes "by 0.5" for a shape that grows to 150 %.
    for (more, scale) in [("smil:by=\"0.5,0.5\"", 1.5), ("smil:by=\"-0.5,-0.5\"", 0.5), ("smil:by=\"1.5,1.5\"", 2.5), ("smil:to=\"3,3\"", 3.0)] {
        let eff = format!(
            "<anim:par smil:begin=\"next\"><anim:par smil:begin=\"0s\"><anim:par smil:begin=\"0s\" smil:fill=\"hold\" presentation:node-type=\"on-click\" presentation:preset-class=\"emphasis\" presentation:preset-id=\"ooo-emphasis-grow-and-shrink\">\
             <anim:animateTransform smil:dur=\"2s\" smil:fill=\"hold\" {more} svg:type=\"scale\" smil:targetElement=\"box\"/></anim:par></anim:par></anim:par>"
        );
        let deck = odp_deck(&eff).deck();
        let s = &deck.slides[0];
        assert!((at(&line(s), s.anims[0].key, None, 1, END).scale - scale).abs() < 1e-3, "{more}: {:?}", s.anims);
    }
}
