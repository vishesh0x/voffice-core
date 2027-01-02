//! Links on shapes and on words of slides: to the web, and from slide to slide. A link inside the file is "#3" (slide 3), "#next",
//! "#previous", "#first", "#last", "#back" or "#end".

use documents_core::slides::click::Jump;
use documents_core::slides::model::{read_entries, set_entry, Deck, DeckEditor, Entries};
use documents_core::slides::{odp, pptx};

const NS: &str = "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn corpus(name: &str) -> Entries {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/corpus").join(name);
    read_entries(&std::fs::read(path).unwrap()).unwrap()
}

fn entry<'a>(e: &'a Entries, key: &str) -> Option<&'a Vec<u8>> {
    e.iter().find(|x| x.0 == key).map(|x| &x.1)
}

fn sp(id: u32, click: &str, words: &str) -> String {
    format!("<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"s{id}\">{click}</p:cNvPr><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"{}\" y=\"100000\"/><a:ext cx=\"90000\" cy=\"90000\"/></a:xfrm><a:prstGeom prst=\"rect\"/><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></p:spPr>{words}</p:sp>", id * 100_000)
}

fn jump(to: &str) -> String {
    format!("<a:hlinkClick r:id=\"\" action=\"ppaction://hlinkshowjump?jump={to}\"/>")
}

/// The first slide of a deck with `shapes`, which can use the relationships rW (the web) and rS (slide 2).
fn deck(shapes: &str) -> pptx::PptxDoc {
    let mut e = corpus("launch.pptx");
    set_entry(&mut e, "ppt/slides/slide1.xml", format!("<p:sld {NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{shapes}</p:spTree></p:cSld></p:sld>").into_bytes());
    let key = "ppt/slides/_rels/slide1.xml.rels";
    let rels = String::from_utf8(entry(&e, key).unwrap().to_vec()).unwrap().replace(
        "</Relationships>",
        &format!("<Relationship Id=\"rW\" Type=\"{REL}/hyperlink\" Target=\"https://example.org/a\" TargetMode=\"External\"/><Relationship Id=\"rS\" Type=\"{REL}/slide\" Target=\"slide2.xml\"/></Relationships>"),
    );
    set_entry(&mut e, key, rels.into_bytes());
    pptx::PptxDoc::new(e)
}

fn links(d: &Deck) -> Vec<(i32, Option<&str>)> {
    d.slides[0].shapes.iter().filter_map(|s| Some((s.key?, s.link.as_deref()))).collect()
}

#[test]
fn shapes_jump_from_slide_to_slide() {
    let shapes = [
        sp(2, "<a:hlinkClick r:id=\"rW\"/>", ""),
        sp(3, "<a:hlinkClick r:id=\"rS\" action=\"ppaction://hlinksldjump\"/>", ""),
        sp(4, &jump("nextslide"), ""),
        sp(5, &jump("previousslide"), ""),
        sp(6, &jump("firstslide"), ""),
        sp(7, &jump("lastslide"), ""),
        sp(8, &jump("lastslideviewed"), ""),
        sp(9, &jump("endshow"), ""),
        sp(10, "<a:hlinkClick r:id=\"\" action=\"ppaction://noaction\"/>", ""),
        sp(11, "<a:hlinkClick r:id=\"rW\" action=\"ppaction://program\"/>", ""),
    ];
    let mut d = deck(&shapes.concat());
    let want = [Some("https://example.org/a"), Some("#2"), Some("#next"), Some("#previous"), Some("#first"), Some("#last"), Some("#back"), Some("#end"), None, None];
    assert_eq!(links(&d.deck()).iter().map(|l| l.1).collect::<Vec<_>>(), want);
    assert_eq!((2..12).map(|i| d.link_of(0, i)).collect::<Vec<_>>(), want.map(|w| w.map(str::to_string)));
    // The slide keeps its link when it goes to another place.
    d.move_slide(1, 2);
    assert_eq!(d.link_of(0, 3).as_deref(), Some("#3"));
}

#[test]
fn shapes_in_groups_and_words_have_links() {
    let run = |link: &str, t: &str| format!("<a:r><a:rPr lang=\"en-US\">{link}</a:rPr><a:t>{t}</a:t></a:r>");
    let words = format!("<p:txBody><a:bodyPr/><a:p>{}{}</a:p><a:p>{}</a:p></p:txBody>", run("", "See "), run("<a:hlinkClick r:id=\"rW\"/>", "here"), run("<a:hlinkClick r:id=\"rS\" action=\"ppaction://hlinksldjump\"/>", "Two"));
    let group = format!("<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"20\" name=\"g\">{}</p:cNvPr><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"900000\" cy=\"900000\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"900000\" cy=\"900000\"/></a:xfrm></p:grpSpPr>{}{}</p:grpSp>", jump("nextslide"), sp(21, &jump("lastslide"), ""), sp(22, "", ""));
    let d = deck(&(sp(2, "", &words) + &group)).deck();
    let s = &d.slides[0].shapes;
    let parts = |i: usize| s[0].lines[i].runs.iter().map(|r| r.link.as_deref()).collect::<Vec<_>>();
    assert_eq!((parts(0), parts(1)), (vec![None, Some("https://example.org/a")], vec![Some("#2")]));
    assert_eq!(links(&d)[1..], [(20, Some("#last")), (20, Some("#next"))]);
}

#[test]
fn a_shape_of_the_layout_has_its_link() {
    let mut e = read_entries(&deck("").write()).unwrap();
    let rels = String::from_utf8(entry(&e, "ppt/slides/_rels/slide1.xml.rels").unwrap().to_vec()).unwrap();
    let name = rels.split("slideLayouts/").nth(1).unwrap().split('"').next().unwrap().to_string();
    let key = format!("ppt/slideLayouts/{name}");
    let x = String::from_utf8(entry(&e, &key).unwrap().to_vec()).unwrap().replace("</p:spTree>", &(sp(77, &jump("firstslide"), "") + "</p:spTree>"));
    set_entry(&mut e, &key, x.into_bytes());
    let d = pptx::PptxDoc::new(e).deck();
    assert!(d.slides[0].shapes.iter().any(|s| s.key.is_none() && s.link.as_deref() == Some("#first")));
}

#[test]
fn a_person_makes_a_jump() {
    let mut d = deck(&sp(2, "", ""));
    for to in ["#2", "#next", "#back", "#end", "https://example.org/b"] {
        d.set_link(0, 2, Some(to));
        let mut back = pptx::PptxDoc::from_bytes(&d.write()).unwrap();
        assert_eq!(back.link_of(0, 2).as_deref(), Some(to));
        assert_eq!(links(&back.deck()), [(2, Some(to))]);
    }
    d.set_link(0, 2, None);
    assert_eq!(d.link_of(0, 2), None);
    // There is no slide 99: nothing changes.
    d.set_link(0, 2, Some("#99"));
    assert_eq!(d.link_of(0, 2), None);
}

fn open(shapes: &str) -> odp::OdpDoc {
    let mut e = corpus("launch.odp");
    let x = String::from_utf8(entry(&e, "content.xml").unwrap().to_vec()).unwrap();
    let at = x.find("<draw:page ").unwrap();
    let end = at + x[at..].find('>').unwrap() + 1;
    set_entry(&mut e, "content.xml", (x[..end].to_string() + shapes + &x[end..]).into_bytes());
    odp::OdpDoc::new(e)
}

#[test]
fn an_open_deck_has_the_same_links() {
    let rect = |inner: &str| format!("<draw:rect svg:width=\"2cm\" svg:height=\"1cm\" svg:x=\"1cm\" svg:y=\"1cm\">{inner}</draw:rect>");
    let on = |a: &str| rect(&format!("<office:event-listeners><presentation:event-listener xmlns:script=\"urn:oasis:names:tc:opendocument:xmlns:script:1.0\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" script:event-name=\"dom:click\" {a}/></office:event-listeners>"));
    let name = {
        let d = corpus("launch.odp");
        let x = String::from_utf8(entry(&d, "content.xml").unwrap().to_vec()).unwrap();
        x.split("<draw:page ").nth(2).unwrap().split("draw:name=\"").nth(1).unwrap().split('"').next().unwrap().to_string()
    };
    let go = |a: &str| on(&format!("presentation:action=\"{a}\""));
    let words = format!("<text:p>A <text:a xmlns:xlink=\"http://www.w3.org/1999/xlink\" xlink:href=\"#{name}\" xlink:type=\"simple\">b</text:a></text:p>");
    let all = [
        on(&format!("presentation:action=\"show\" xlink:href=\"#{name}\"")),
        on("presentation:action=\"show\" xlink:href=\"https://example.org/a\""),
        go("next-page"), go("previous-page"), go("first-page"), go("last-page"), go("stop"), go("none"),
        format!("<draw:a xmlns:xlink=\"http://www.w3.org/1999/xlink\" xlink:href=\"#{name}\">{}</draw:a>", rect("")),
        rect(&words),
    ];
    let mut d = open(&all.concat());
    let s = &d.deck().slides[0].shapes;
    let at = s.iter().position(|s| s.link.as_deref() == Some("#2")).unwrap();
    let got: Vec<_> = s[at..at + 10].iter().map(|s| s.link.as_deref()).collect();
    assert_eq!(got, [Some("#2"), Some("https://example.org/a"), Some("#next"), Some("#previous"), Some("#first"), Some("#last"), Some("#end"), None, Some("#2"), None]);
    assert_eq!(s[at + 9].lines[0].runs.iter().map(|r| r.link.as_deref()).collect::<Vec<_>>(), [None, Some("#2")]);
    let id = d.objects(0).iter().find(|o| o.label.starts_with("A ")).unwrap().id;
    for to in ["#2", "#next", "#end", "https://example.org/b"] {
        d.set_link(0, id, Some(to));
        assert_eq!(d.link_of(0, id).as_deref(), Some(to));
        let mut back = odp::OdpDoc::from_bytes(&d.write()).unwrap();
        assert!(back.deck().slides[0].shapes.iter().filter(|s| s.link.as_deref() == Some(to)).count() >= 1, "{to}");
    }
}

#[test]
fn a_jump_goes_to_a_slide_that_shows() {
    let hidden = [true, false, true, false, false];
    let to = |t: &str, at: usize, before: Option<usize>| Jump::of(t).unwrap().to(at, before, &hidden);
    assert_eq!((to("#3", 1, None), to("#next", 1, None), to("#previous", 3, None)), (Some(2), Some(3), Some(1)));
    assert_eq!((to("#first", 3, None), to("#last", 1, None), to("#back", 4, Some(1)), to("#back", 4, None)), (Some(1), Some(4), Some(1), Some(4)));
    // After the last slide the show ends, and there is nothing before the first one.
    assert_eq!((to("#next", 4, None), to("#previous", 1, None), to("#end", 1, None), to("#9", 1, None)), (None, Some(1), None, Some(1)));
    assert!(Jump::of("https://example.org/#2").is_none() && Jump::of("#Chapter").is_none() && Jump::of("#0").is_none());
}
