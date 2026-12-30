//! The slide show over time: the timing that PowerPoint and LibreOffice write is read from whole files, and the look of each shape and
//! each paragraph is checked at many moments, not only that the timing is there.

use documents_core::slides::fx::{self, Anim, EffectClass, ShapeState, Tap, Timeline, TransitionKind, Trigger};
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
    timing_with(effects, "")
}

/// The click groups of a sequence.
fn groups(effects: &[(bool, String)]) -> String {
    let mut clicks: Vec<String> = Vec::new();
    for (i, (click, xml)) in effects.iter().enumerate() {
        if *click || i == 0 {
            clicks.push(String::new());
        }
        *clicks.last_mut().unwrap() += xml;
    }
    clicks
        .iter()
        .map(|c| format!("<p:par><p:cTn id=\"9\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\"/></p:stCondLst><p:childTnLst><p:par><p:cTn id=\"9\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>{c}</p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>"))
        .collect()
}

/// The timing with more sequences after the main one.
fn timing_with(effects: &[(bool, String)], more: &str) -> String {
    let main = groups(effects);
    format!("<p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" restart=\"never\" nodeType=\"tmRoot\"><p:childTnLst><p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst>{main}</p:childTnLst></p:cTn></p:seq>{more}</p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>")
}

fn shape(id: u32, paras: &[&str]) -> String {
    let text: String = paras.iter().map(|t| if t.is_empty() { "<a:p/>".into() } else { format!("<a:p><a:r><a:rPr lang=\"en-US\"/><a:t>{t}</a:t></a:r></a:p>") }).collect();
    format!("<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"S{id}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"914400\" y=\"914400\"/><a:ext cx=\"3000000\" cy=\"2000000\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr/><a:lstStyle/>{text}</p:txBody></p:sp>")
}

fn deck(shapes: &str, transition: &str, effects: &[(bool, String)]) -> pptx::PptxDoc {
    deck_timed(shapes, transition, &timing(effects))
}

fn deck_timed(shapes: &str, transition: &str, timing: &str) -> pptx::PptxDoc {
    let mut e = corpus("launch.pptx");
    let xml = format!(
        "<p:sld xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{shapes}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>{transition}{timing}</p:sld>"
    );
    set_entry(&mut e, "ppt/slides/slide1.xml", xml.into_bytes());
    pptx::PptxDoc::new(e)
}

fn line(s: &SlideM) -> Timeline {
    let keys: Vec<u32> = s.shapes.iter().filter_map(|s| s.key).map(|k| k as u32).collect();
    Timeline::with_text(&s.anims, &keys, &fx::texts_of(&s.shapes))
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

// ------------------------------------------------------------------------------------------------------- text by word and by letter

fn iterate(ty: &str, gap: &str) -> String {
    format!("<p:iterate type=\"{ty}\">{gap}</p:iterate>")
}

/// A fade of 500 ms on a click, of the shape or of one paragraph, by word or by letter.
fn by_piece(class: &str, id: u32, para: Option<(u16, u16)>, ty: &str, gap: &str) -> (bool, String) {
    let t = target(id, para);
    let body = if class == "exit" { filter(&t, "out", "fade", 500) } else { show(&t) + &filter(&t, "in", "fade", 500) };
    let (click, xml) = effect(class, 10, 0, "clickEffect", 0, "", &body);
    (click, xml.replacen("<p:childTnLst>", &(iterate(ty, gap) + "<p:childTnLst>"), 1))
}

/// The pieces of a paragraph at a moment: what is seen of its text, and how ("One=there two=moving").
fn pieces(s: &SlideM, l: &Timeline, key: u32, para: u16, click: u32, t: u32) -> String {
    let text: Vec<u16> = s.shapes.iter().filter(|x| x.key == Some(key as i32)).flat_map(|x| &x.lines).find(|x| x.at == para).unwrap().text.encode_utf16().collect();
    let all = l.text_at(click, t, &[]);
    let runs = &all.iter().find(|x| x.key == key && x.para == para).unwrap_or_else(|| panic!("no pieces for {para} in {all:?}")).runs;
    assert_eq!((runs[0].from, runs.last().unwrap().to), (0, text.len() as u32), "the runs are all of the text");
    assert!(runs.windows(2).all(|w| w[0].to == w[1].from), "with no hole: {runs:?}");
    runs.iter().map(|r| format!("{}={}", String::from_utf16(&text[r.from as usize..r.to as usize]).unwrap().trim(), seen(r.state))).collect::<Vec<_>>().join(" ")
}

#[test]
fn text_comes_in_word_by_word() {
    let mut d = deck(&shape(4, &["One two three"]), "", &[by_piece("entr", 4, Some((0, 0)), "wd", "<p:tmPct val=\"50000\"/>")]);
    for saved in [false, true] {
        let deck = d.deck();
        let s = &deck.slides[0];
        let l = line(s);
        assert_eq!(l.clicks(), 1, "saved {saved}");
        // Each word takes 500 ms and starts 250 ms after the one before it.
        assert_eq!(l.click_duration_ms(1), 1000, "saved {saved}");
        let row: Vec<String> = [(0, END), (1, 100), (1, 300), (1, 600), (1, 900), (1, END)].iter().map(|&(c, t)| pieces(s, &l, 4, 0, c, t)).collect();
        assert_eq!(row, ["One two three=hidden", "One=moving two three=hidden", "One=moving two=moving three=hidden", "One=there two=moving three=moving", "One two=there three=moving", "One two three=there"], "saved {saved}");
        // The paragraph itself does not fade a second time.
        assert_eq!(seen(at(&l, 4, Some(0), 1, 100)), "there");
        let anims = s.anims.clone();
        d.set_anims(0, &anims);
        d = pptx::PptxDoc::from_bytes(&d.write()).unwrap();
        assert_eq!(d.deck().slides[0].anims, anims);
    }
}

#[test]
fn letters_are_what_a_reader_sees_as_one() {
    // A vowel sign, a joined sign and a letter with its accent stay with their letter; spaces take no time.
    let mut d = deck(&shape(4, &["कि ab e\u{301}👨‍👩‍👧"]), "", &[by_piece("entr", 4, Some((0, 0)), "lt", "<p:tmAbs val=\"100\"/>")]);
    let deck = d.deck();
    let s = &deck.slides[0];
    let l = line(s);
    assert_eq!(l.click_duration_ms(1), 500 + 4 * 100);
    assert_eq!(pieces(s, &l, 4, 0, 1, 250), "कि=moving a=moving b=moving e\u{301}👨‍👩‍👧=hidden");
}

#[test]
fn a_whole_title_by_letter_goes_on_from_paragraph_to_paragraph() {
    let mut d = deck(&shape(4, &["ab", "", "cd"]), "", &[by_piece("entr", 4, None, "lt", "<p:tmAbs val=\"1000\"/>"), by_piece("exit", 4, None, "wd", "<p:tmAbs val=\"1000\"/>")]);
    let deck = d.deck();
    let s = &deck.slides[0];
    let l = line(s);
    assert_eq!(l.click_duration_ms(1), 3500);
    assert_eq!((pieces(s, &l, 4, 0, 0, END), pieces(s, &l, 4, 2, 0, END)), ("ab=hidden".into(), "cd=hidden".into()));
    assert_eq!((pieces(s, &l, 4, 0, 1, 1200), pieces(s, &l, 4, 2, 1, 1200)), ("a=there b=moving".into(), "cd=hidden".into()));
    assert_eq!((pieces(s, &l, 4, 0, 1, 2200), pieces(s, &l, 4, 2, 1, 2200)), ("ab=there".into(), "c=moving d=hidden".into()));
    // The box of the text comes with the first letter, and goes with the first word.
    assert_eq!([seen(at(&l, 4, None, 0, END)), seen(at(&l, 4, None, 1, 200)), seen(at(&l, 4, None, 1, END))], ["hidden", "moving", "there"]);
    assert_eq!((pieces(s, &l, 4, 0, 2, 600), pieces(s, &l, 4, 2, 2, 600)), ("ab=hidden".into(), "cd=there".into()));
    assert_eq!((pieces(s, &l, 4, 0, 2, END), pieces(s, &l, 4, 2, 2, END)), ("ab=hidden".into(), "cd=hidden".into()));
}

#[test]
fn what_comes_after_text_by_word_waits_for_its_last_word() {
    let mut d = deck(&(shape(4, &["One two three"]) + &shape(5, &[])), "", &[by_piece("entr", 4, Some((0, 0)), "wd", "<p:tmAbs val=\"500\"/>"), fade_in(5, "afterEffect", None)]);
    let deck = d.deck();
    let l = line(&deck.slides[0]);
    assert_eq!([seen(at(&l, 5, None, 1, 1400)), seen(at(&l, 5, None, 1, 1700)), seen(at(&l, 5, None, 1, END))], ["hidden", "moving", "there"]);
    // With no text at hand it plays as a whole, and so does a calm show.
    for l in [Timeline::new(&deck.slides[0].anims, &[4, 5]), Timeline::with_text(&fx::calm(&deck.slides[0].anims), &[4, 5], &fx::texts_of(&deck.slides[0].shapes))] {
        assert_eq!(l.click_duration_ms(1), 1000);
        assert_eq!(seen(at(&l, 4, Some(0), 1, 250)), "moving");
        assert!(l.text_at(1, 250, &[]).is_empty());
    }
}

#[test]
fn odp_text_by_letter_is_read_and_kept() {
    let eff = odp_effect("iterate", "ooo-entrance-fade-in", "", " anim:iterate-type=\"by-letter\" anim:iterate-interval=\"0.1s\"", "p1");
    let mut d = odp_deck(&eff);
    for saved in [false, true] {
        let deck = d.deck();
        let s = &deck.slides[0];
        let l = line(s);
        let key = s.anims[0].key;
        assert_eq!(l.click_duration_ms(1), 700, "saved {saved}");
        assert_eq!(pieces(s, &l, key, 0, 1, 550), "O=there n=moving e=moving", "saved {saved}");
        let anims = s.anims.clone();
        d.set_anims(0, &anims);
        let bytes = d.write();
        assert!(xml_of(&bytes).contains("anim:iterate-type=\"by-letter\""));
        d = odp::OdpDoc::from_bytes(&bytes).unwrap();
    }
}

// ------------------------------------------------------------------------------------------------------------- a tap on a shape

/// A sequence that starts with a click on a shape, as PowerPoint writes it.
fn on_tap(id: u32, effects: &[(bool, String)]) -> String {
    let cond = format!("<p:cond evt=\"onClick\" delay=\"0\"><p:tgtEl><p:spTgt spid=\"{id}\"/></p:tgtEl></p:cond>");
    format!("<p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"9\" restart=\"whenNotActive\" fill=\"hold\" evtFilter=\"cancelBubble\" nodeType=\"interactiveSeq\"><p:stCondLst>{cond}</p:stCondLst><p:endSync evt=\"end\" delay=\"0\"><p:rtn val=\"all\"/></p:endSync><p:childTnLst>{}</p:childTnLst></p:cTn><p:nextCondLst>{cond}</p:nextCondLst></p:seq>", groups(effects).replace("delay=\"indefinite\"", "delay=\"0\""))
}

fn fade_out(id: u32) -> (bool, String) {
    let t = target(id, None);
    effect("exit", 10, 0, "clickEffect", 0, "", &filter(&t, "out", "fade", 500))
}

/// The look of a shape after these taps.
fn tapped(l: &Timeline, key: u32, click: u32, taps: &[Tap]) -> &'static str {
    seen(*l.look(click, END, taps).iter().find(|s| s.key == key && s.para.is_none()).unwrap())
}

/// `taps` with one more, made `ms` ago; those before it are over.
fn tap(l: &Timeline, taps: &[Tap], on: u32, click: u32, ms: u32) -> Vec<Tap> {
    let mut all = l.tap(taps, on, click).unwrap();
    all.iter_mut().for_each(|t| t.t_ms = END);
    all.last_mut().unwrap().t_ms = ms;
    all
}

#[test]
fn an_effect_starts_with_a_tap_on_its_shape() {
    let two = timing_with(&[fade_in(6, "clickEffect", None)], &(on_tap(4, &[fade_in(5, "clickEffect", None), fade_out(5)]) + &on_tap(6, &[fade_out(4)])));
    let mut d = deck_timed(&(shape(4, &[]) + &shape(5, &[]) + &shape(6, &[])), "", &two);
    for saved in [false, true] {
        let deck = d.deck();
        let s = &deck.slides[0];
        let l = line(s);
        assert_eq!(l.clicks(), 1, "only the main sequence takes clicks (saved {saved})");
        assert_eq!([4, 5, 6].map(|k| seen(at(&l, k, None, 0, END))), ["there", "hidden", "hidden"], "saved {saved}");
        // A click for the next step leaves them as they are.
        assert_eq!([4, 5, 6].map(|k| seen(at(&l, k, None, 1, END))), ["there", "hidden", "there"], "saved {saved}");
        // The first tap brings the shape, the next one takes it away, and then it starts again.
        let one = tap(&l, &[], 4, 0, 250);
        assert_eq!(tapped(&l, 5, 0, &one), "moving", "saved {saved}");
        assert_eq!(l.tap_ms(4, one[0].click), 500);
        let one = tap(&l, &[], 4, 0, END);
        assert_eq!(tapped(&l, 5, 0, &one), "there");
        let two = tap(&l, &one, 4, 0, END);
        assert_eq!(tapped(&l, 5, 0, &two), "hidden");
        let three = tap(&l, &two, 4, 0, END);
        assert_eq!((tapped(&l, 5, 0, &three), three.len()), ("there", 1));
        assert!(one[0].id != two[1].id && two[1].id != three[0].id, "each tap has its own name");
        // It stays there after the next click, and is not there on a step before the tap.
        let later = tap(&l, &[], 4, 1, END);
        assert_eq!([tapped(&l, 5, 1, &later), tapped(&l, 5, 0, &later), tapped(&l, 5, 1, &three)], ["there", "hidden", "there"]);
        // A shape that starts nothing.
        assert!(l.tap(&[], 5, 0).is_none());
        let anims = s.anims.clone();
        d.set_anims(0, &anims);
        d = pptx::PptxDoc::from_bytes(&d.write()).unwrap();
        assert_eq!(d.deck().slides[0].anims, anims, "the save keeps them");
    }
}

#[test]
fn a_tap_finds_the_shape_that_can_be_seen_there() {
    let t = timing_with(&[fade_in(6, "clickEffect", None)], &(on_tap(4, &[fade_in(5, "clickEffect", None)]) + &on_tap(6, &[fade_out(5)])));
    let mut d = deck_timed(&(shape(4, &[]) + &shape(5, &[]) + &shape(6, &[])), "", &t);
    let l = line(&d.deck().slides[0]);
    // Shape 6 lies over a part of shape 4 and comes with the first click.
    let boxes = [(4, (0.1, 0.1, 0.4, 0.4), 0.0), (5, (0.1, 0.1, 0.8, 0.8), 0.0), (6, (0.3, 0.3, 0.4, 0.4), 0.0)];
    assert_eq!(l.tapped(0.4, 0.4, 1.0, &boxes, 0, END, &[]), Some(4));
    assert_eq!(l.tapped(0.4, 0.4, 1.0, &boxes, 1, END, &[]), Some(6));
    assert_eq!(l.tapped(0.2, 0.2, 1.0, &boxes, 1, END, &[]), Some(4));
    assert_eq!(l.tapped(0.9, 0.9, 1.0, &boxes, 1, END, &[]), None);
    // A turned bar: a quarter turn makes the wide one tall.
    let bar = [(4, (0.2, 0.45, 0.6, 0.1), 90.0)];
    assert_eq!((l.tapped(0.5, 0.7, 1.0, &bar, 0, END, &[]), l.tapped(0.25, 0.5, 1.0, &bar, 0, END, &[])), (Some(4), None));
}

#[test]
fn odp_effects_start_with_a_tap_on_their_shape() {
    let eff = odp_effect("par", "ooo-entrance-fade-in", "", "", "box").replacen("smil:begin=\"next\"", "smil:begin=\"star.click+0s\"", 1);
    let mut d = odp_deck("");
    // The sequence of the tap stands after the main one, and the shape to tap stands on the page.
    let mut e = read_entries(&d.write()).unwrap();
    let i = e.iter().position(|p| p.0 == "content.xml").unwrap();
    let xml = String::from_utf8(e[i].1.clone()).unwrap();
    let at_seq = xml.find("<anim:seq presentation:node-type=\"main-sequence\"").unwrap();
    let xml = format!("{}<anim:seq presentation:node-type=\"interactive-sequence\">{eff}</anim:seq>{}", &xml[..at_seq], &xml[at_seq..]);
    let xml = xml.replacen("<draw:frame xml:id=\"box\"", "<draw:rect xml:id=\"star\" draw:id=\"star\" svg:width=\"3cm\" svg:height=\"3cm\" svg:x=\"20cm\" svg:y=\"2cm\"/><draw:frame xml:id=\"box\"", 1);
    e[i].1 = xml.into_bytes();
    d = odp::OdpDoc::from_bytes(&write_entries(&e, true)).unwrap();
    for saved in [false, true] {
        let deck = d.deck();
        let s = &deck.slides[0];
        assert_eq!(s.anims.len(), 1, "saved {saved}");
        let (key, on) = (s.anims[0].key, s.anims[0].on.unwrap());
        let l = line(s);
        assert_eq!((l.clicks(), seen(at(&l, key, None, 0, END))), (0, "hidden"), "saved {saved}");
        assert_eq!(tapped(&l, key, 0, &tap(&l, &[], on, 0, END)), "there", "saved {saved}");
        let anims = s.anims.clone();
        d.set_anims(0, &anims);
        d = odp::OdpDoc::from_bytes(&d.write()).unwrap();
    }
}

#[test]
fn a_shape_that_goes_takes_only_its_own_effects() {
    let t = timing_with(&[fade_in(6, "clickEffect", None), by_piece("entr", 4, Some((0, 0)), "wd", "<p:tmAbs val=\"500\"/>"), fade_out(5)], &(on_tap(6, &[fade_in(7, "clickEffect", None)]) + &on_tap(4, &[fade_in(8, "clickEffect", None)])));
    let shapes: String = [4, 5, 6, 7, 8].iter().map(|k| shape(*k, &["One two"])).collect();
    let mut d = deck_timed(&shapes, "", &t);
    let before = d.deck().slides[0].anims.clone();
    assert_eq!(before.len(), 5);
    d.remove_object(0, 6);
    // Shape 6 had an effect of its own, and a tap on it started another one.
    let rest: Vec<Anim> = before.into_iter().filter(|a| a.key != 6 && a.on != Some(6)).collect();
    assert_eq!(d.deck().slides[0].anims, rest);
    // Two shapes that become one group: the others keep their effects as they are.
    assert!(d.group_objects(0, &[5, 7]).is_some());
    assert_eq!(d.deck().slides[0].anims, rest.into_iter().filter(|a| ![5, 7].contains(&a.key)).collect::<Vec<_>>());
}
