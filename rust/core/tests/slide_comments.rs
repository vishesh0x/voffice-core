//! Comments on slides: the old and the new form of .pptx files, and those of .odp files.

use documents_core::slides::comments::SlideComment;
use documents_core::slides::model::{read_entries, set_entry, DeckEditor, Entries};
use documents_core::slides::{odp, pptx};

const P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const P188: &str = "http://schemas.microsoft.com/office/powerpoint/2018/8/main";

fn corpus(name: &str) -> Entries {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/corpus").join(name);
    read_entries(&std::fs::read(path).unwrap()).unwrap()
}

fn text(e: &Entries, key: &str) -> Option<String> {
    e.iter().find(|x| x.0 == key).map(|x| String::from_utf8_lossy(&x.1).into_owned())
}

fn link(e: &mut Entries, rels: &str, kind: &str, target: &str) {
    let r = text(e, rels).unwrap().replace("</Relationships>", &format!("<Relationship Id=\"rCm{}\" Type=\"{kind}\" Target=\"{target}\"/></Relationships>", target.len()));
    set_entry(e, rels, r.into_bytes());
}

const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const MS: &str = "http://schemas.microsoft.com/office/2018/10/relationships";

/// A file with two comments of two persons on the first slide, in the old form; the second is an answer.
fn old() -> Entries {
    let mut e = corpus("launch.pptx");
    let authors = format!("<p:cmAuthorLst xmlns:p=\"{P}\"><p:cmAuthor id=\"0\" name=\"Asha Rao\" initials=\"AR\" lastIdx=\"4\" clrIdx=\"0\"/><p:cmAuthor id=\"3\" name=\"Ben &amp; Co\" initials=\"B\" lastIdx=\"1\" clrIdx=\"1\"/></p:cmAuthorLst>");
    let list = format!(
        "<p:cmLst xmlns:p=\"{P}\"><p:cm authorId=\"0\" dt=\"2026-05-01T10:00:00.000\" idx=\"4\"><p:pos x=\"576\" y=\"288\"/><p:text>First\nline &lt;two&gt;</p:text></p:cm>\
         <p:cm authorId=\"3\" dt=\"2026-05-02T10:00:00.000\" idx=\"1\"><p:pos x=\"576\" y=\"288\"/><p:text>An answer</p:text><p:extLst><p:ext uri=\"{{C676402C-5697-4E1C-873F-D02D1690AC5C}}\"><p15:threadingInfo xmlns:p15=\"http://schemas.microsoft.com/office/powerpoint/2012/main\" timeZoneBias=\"-330\"><p15:parentCm authorId=\"0\" idx=\"4\"/></p15:threadingInfo></p:ext></p:extLst></p:cm></p:cmLst>"
    );
    set_entry(&mut e, "ppt/commentAuthors.xml", authors.into_bytes());
    set_entry(&mut e, "ppt/comments/comment7.xml", list.into_bytes());
    link(&mut e, "ppt/slides/_rels/slide1.xml.rels", &format!("{REL}/comments"), "../comments/comment7.xml");
    link(&mut e, "ppt/_rels/presentation.xml.rels", &format!("{REL}/commentAuthors"), "commentAuthors.xml");
    e
}

/// The same in the new form, with a state.
fn new() -> Entries {
    let mut e = corpus("launch.pptx");
    let authors = format!("<p188:authorLst xmlns:p188=\"{P188}\"><p188:author id=\"{{A}}\" name=\"Asha Rao\" initials=\"AR\" userId=\"u\" providerId=\"AD\"/></p188:authorLst>");
    let body = |t: &str| format!("<p188:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang=\"en-GB\" b=\"1\"/><a:t>{t}</a:t></a:r></a:p></p188:txBody>");
    let list = format!(
        "<p188:cmLst xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:p188=\"{P188}\"><p188:cm id=\"{{1}}\" authorId=\"{{A}}\" status=\"resolved\" created=\"2026-08-21T16:22:22.914\"><x:sldMk xmlns:x=\"urn:x\"/><p188:pos x=\"914400\" y=\"457200\"/>\
         <p188:replyLst><p188:reply id=\"{{2}}\" authorId=\"{{A}}\" created=\"2026-08-21T16:23:00.000\">{}</p188:reply></p188:replyLst>{}</p188:cm></p188:cmLst>",
        body("Yes"),
        body("Make it larger")
    );
    set_entry(&mut e, "ppt/authors.xml", authors.into_bytes());
    set_entry(&mut e, "ppt/comments/modernComment_100_0.xml", list.into_bytes());
    link(&mut e, "ppt/slides/_rels/slide1.xml.rels", &format!("{MS}/comments"), "../comments/modernComment_100_0.xml");
    link(&mut e, "ppt/_rels/presentation.xml.rels", &format!("{MS}/authors"), "authors.xml");
    e
}

fn again(d: &mut dyn DeckEditor) -> pptx::PptxDoc {
    pptx::PptxDoc::new(read_entries(&d.write()).unwrap())
}

fn note(author: &str, text: &str) -> SlideComment {
    SlideComment { author: author.into(), initials: String::new(), date: "2027-01-02T08:00:00".into(), text: text.into(), x: Some(0.5), y: Some(0.25), ..Default::default() }
}

fn texts(d: &mut dyn DeckEditor, slide: i32) -> Vec<(String, String, bool)> {
    d.comments(slide).into_iter().map(|c| (c.author, c.text, !c.parent.is_empty())).collect()
}

fn s(a: &str, t: &str, answer: bool) -> (String, String, bool) {
    (a.into(), t.into(), answer)
}

#[test]
fn old_comments_show_change_and_go() {
    let mut d = pptx::PptxDoc::new(old());
    let all = d.comments(0);
    assert_eq!(texts(&mut d, 0), [s("Asha Rao", "First\nline <two>", false), s("Ben & Co", "An answer", true)]);
    assert_eq!((all[0].initials.as_str(), all[0].date.as_str(), all[1].parent == all[0].id, all[0].done), ("AR", "2026-05-01T10:00:00.000", true, false));
    // A place of 576 is one inch.
    let (w, h) = (d.deck().w_pt, d.deck().h_pt);
    assert!((all[0].x.unwrap() * w - 72.0).abs() < 0.1 && (all[0].y.unwrap() * h - 36.0).abs() < 0.1, "{all:?}");
    assert!(d.comments(1).is_empty() && d.comments(99).is_empty() && d.comments(-1).is_empty());
    assert!(!d.changed());

    // An answer of a new person, and a changed text.
    let id = d.put_comment(0, &SlideComment { parent: all[0].id.clone(), ..note("Chitra", "Me too") }).unwrap();
    assert_eq!(d.put_comment(0, &SlideComment { text: "New & better".into(), ..all[0].clone() }), Some(all[0].id.clone()));
    assert!(d.changed());
    let mut b = again(&mut d);
    assert_eq!(texts(&mut b, 0), [s("Asha Rao", "New & better", false), s("Ben & Co", "An answer", true), s("Chitra", "Me too", true)]);
    let now = b.comments(0);
    assert_eq!((&now[2].id, &now[2].parent, now[2].initials.as_str(), now[2].date.as_str()), (&id, &all[0].id, "C", "2027-01-02T08:00:00"));
    // A file of this form has no place for a state.
    assert!(!b.comment_states(0));
    assert_eq!(b.put_comment(0, &SlideComment { done: true, ..now[0].clone() }), Some(now[0].id.clone()));
    assert!(!b.comments(0)[0].done);

    // The first one goes with its answers, and the part of an empty list goes too.
    assert!(!b.remove_comment(0, "nobody"));
    assert!(b.remove_comment(0, &now[1].id));
    assert_eq!(b.comments(0).len(), 2);
    assert!(b.remove_comment(0, &now[0].id));
    let out = read_entries(&b.write()).unwrap();
    assert!(text(&out, "ppt/comments/comment7.xml").is_none() && !text(&out, "ppt/slides/_rels/slide1.xml.rels").unwrap().contains("comment7") && !text(&out, "[Content_Types].xml").unwrap().contains("comment7"));
}

#[test]
fn new_comments_show_change_and_keep_the_rest() {
    let mut d = pptx::PptxDoc::new(new());
    let all = d.comments(0);
    assert_eq!(texts(&mut d, 0), [s("Asha Rao", "Make it larger", false), s("Asha Rao", "Yes", true)]);
    assert!(all[0].done && !all[1].done && all[1].parent == all[0].id && d.comment_states(0));
    let w = d.deck().w_pt;
    assert!((all[0].x.unwrap() * w - 72.0).abs() < 0.1);
    d.put_comment(0, &SlideComment { done: false, ..all[0].clone() }).unwrap();
    let id = d.put_comment(0, &SlideComment { parent: all[0].id.clone(), ..note("Asha Rao", "One\nTwo") }).unwrap();
    // A new one on a slide without comments takes the form of the file.
    let other = d.put_comment(1, &note("Dev", "On slide 2")).unwrap();
    let out = read_entries(&d.write()).unwrap();
    let x = text(&out, "ppt/comments/modernComment_100_0.xml").unwrap();
    assert!(x.contains("b=\"1\"") && x.contains("sldMk") && !x.contains("resolved"), "{x}");
    let mut b = pptx::PptxDoc::new(out.clone());
    assert_eq!(texts(&mut b, 0), [s("Asha Rao", "Make it larger", false), s("Asha Rao", "Yes", true), s("Asha Rao", "One\nTwo", true)]);
    assert_eq!((&b.comments(0)[2].id, b.comments(0)[0].done), (&id, false));
    assert_eq!((texts(&mut b, 1), &b.comments(1)[0].id), (vec![s("Dev", "On slide 2", false)], &other));
    let authors = text(&out, "ppt/authors.xml").unwrap();
    assert_eq!((authors.matches("name=\"Asha Rao\"").count(), authors.matches("name=\"Dev\"").count()), (1, 1));
    assert!(text(&out, "[Content_Types].xml").unwrap().matches("application/vnd.ms-powerpoint.comments+xml").count() >= 1);
    assert!(b.remove_comment(0, "{2}") && b.comments(0).len() == 2);
}

#[test]
fn a_file_without_comments_gets_them() {
    let mut d = pptx::PptxDoc::new(corpus("launch.pptx"));
    assert!(d.put_comment(0, &SlideComment { text: " \n".into(), ..note("A", "") }).is_none(), "an empty comment is none");
    assert!(d.put_comment(99, &note("A", "x")).is_none());
    assert!(d.put_comment(0, &SlideComment { parent: "nobody".into(), ..note("A", "x") }).is_none());
    d.put_comment(0, &note("Asha Rao", "Hello")).unwrap();
    d.put_comment(1, &note("Asha Rao", "There")).unwrap();
    let out = read_entries(&d.write()).unwrap();
    let ct = text(&out, "[Content_Types].xml").unwrap();
    assert!(ct.contains("presentationml.comments+xml") && ct.contains("presentationml.commentAuthors+xml"), "{ct}");
    assert!(text(&out, "ppt/_rels/presentation.xml.rels").unwrap().contains("/commentAuthors\""));
    let a = text(&out, "ppt/commentAuthors.xml").unwrap();
    assert!(a.contains("initials=\"AR\"") && a.contains("lastIdx=\"2\""), "{a}");
    let mut b = pptx::PptxDoc::new(out);
    assert_eq!((texts(&mut b, 0), texts(&mut b, 1)), (vec![s("Asha Rao", "Hello", false)], vec![s("Asha Rao", "There", false)]));
    let c = &b.comments(0)[0];
    assert!((c.x.unwrap() - 0.5).abs() < 0.001 && (c.y.unwrap() - 0.25).abs() < 0.001, "{c:?}");
}

#[test]
fn a_copy_of_a_slide_has_comments_of_its_own() {
    for e in [old(), new()] {
        let mut d = pptx::PptxDoc::new(e);
        d.duplicate(0);
        let c = d.comments(1);
        assert_eq!(c.len(), 2);
        d.put_comment(1, &SlideComment { text: "Other".into(), ..c[0].clone() }).unwrap();
        let mut b = again(&mut d);
        assert_eq!(b.comments(1)[0].text, "Other");
        assert_ne!(b.comments(0)[0].text, "Other");
        b.delete(1);
        assert_eq!(again(&mut b).comments(0).len(), 2);
    }
}

#[test]
fn comments_of_odp_files() {
    let mut e = corpus("launch.odp");
    let x = text(&e, "content.xml").unwrap();
    let at = x.find("<draw:page ").and_then(|i| x[i..].find('>').map(|k| i + k + 1)).unwrap();
    let cm = "<office:annotation svg:x=\"2.54cm\" svg:y=\"1.27cm\"><dc:creator>Asha Rao</dc:creator><dc:date>2026-05-01T10:00:00</dc:date><meta:creator-initials>AR</meta:creator-initials><text:p>One<text:s text:c=\"2\"/>x</text:p><text:p><text:span>Two</text:span></text:p></office:annotation>";
    set_entry(&mut e, "content.xml", format!("{}{cm}{}", &x[..at], &x[at..]).into_bytes());
    let mut d = odp::OdpDoc::new(e);
    let all = d.comments(0);
    assert_eq!(texts(&mut d, 0), [s("Asha Rao", "One  x\nTwo", false)]);
    let w = d.deck().w_pt;
    assert!((all[0].x.unwrap() * w - 72.0).abs() < 0.1 && all[0].initials == "AR" && d.comment_states(0));
    d.put_comment(0, &SlideComment { done: true, ..all[0].clone() }).unwrap();
    d.put_comment(0, &SlideComment { parent: all[0].id.clone(), ..note("Ben", "Yes  <b>") }).unwrap();
    d.put_comment(1, &note("Ben", "Two")).unwrap();
    let mut b = odp::OdpDoc::new(read_entries(&d.write()).unwrap());
    assert_eq!(texts(&mut b, 0), [s("Asha Rao", "One  x\nTwo", false), s("Ben", "Yes  <b>", true)]);
    let now = b.comments(0);
    assert!(now[0].done && now[1].parent == now[0].id && now[1].date == "2027-01-02T08:00:00", "{now:?}");
    assert_eq!(texts(&mut b, 1), [s("Ben", "Two", false)]);
    assert!((b.comments(1)[0].x.unwrap() - 0.5).abs() < 0.001);
    b.put_comment(0, &SlideComment { text: "Later".into(), ..now[1].clone() }).unwrap();
    assert_eq!(b.comments(0)[1].text, "Later");
    assert!(b.remove_comment(0, &now[0].id));
    assert!(b.comments(0).is_empty() && b.comments(1).len() == 1);
}

#[test]
fn dates_have_the_zone_of_their_form() {
    let date = |d: &str| SlideComment { date: d.into(), ..note("A", "x") };
    let written = |mut d: pptx::PptxDoc, t: &str| {
        let id = d.put_comment(0, &date(t)).unwrap();
        let x = read_entries(&d.write()).unwrap().into_iter().filter(|e| e.0.starts_with("ppt/comments/")).map(|e| String::from_utf8(e.1).unwrap()).collect::<String>();
        (x, d.comments(0).into_iter().find(|c| c.id == id).unwrap().date)
    };
    // The new form counts in UTC and does not say so.
    assert_eq!(pptx::PptxDoc::new(new()).comments(0)[0].date, "2026-08-21T16:22:22.914Z");
    let (x, back) = written(pptx::PptxDoc::new(new()), "2027-01-01T01:10:05+05:30");
    assert!(x.contains("created=\"2026-12-31T19:40:05.000\"") && back == "2026-12-31T19:40:05.000Z", "{back}");
    assert_eq!(written(pptx::PptxDoc::new(new()), "2027-01-01T20:10:05-08:00").1, "2027-01-02T04:10:05.000Z");
    assert_eq!(written(pptx::PptxDoc::new(new()), "2027-01-01T20:10:05Z").1, "2027-01-01T20:10:05.000Z");
    // The old one has the time of the clock on the wall.
    let (x, back) = written(pptx::PptxDoc::new(old()), "2027-01-01T01:10:05+05:30");
    assert!(x.contains("dt=\"2027-01-01T01:10:05\"") && back == "2027-01-01T01:10:05", "{back}");
    assert_eq!(written(pptx::PptxDoc::new(old()), "no date").1, "no date");
    assert_eq!(written(pptx::PptxDoc::new(new()), "").1, "");
}
