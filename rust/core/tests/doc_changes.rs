//! Recorded changes over whole paragraphs, in tables, and in .odt files: read, saved, accepted and rejected.

use documents_core::doc::{changes, docx, odt, Doc, Para, PStyle, RevBy, Run, Table};
use documents_core::edit::word::{Kind, WordEdit};
use documents_core::edit::{Addr, Pos};
use std::sync::Arc;

fn by(n: &str) -> Option<Arc<RevBy>> {
    Some(Arc::new(RevBy { author: n.into(), date: "2024-05-01T10:00:00Z".into() }))
}

fn run(t: &str, rev: i32) -> Run {
    Run { text: t.into(), rev, by: if rev == 0 { None } else { by("Asha") }, ..Run::default() }
}

fn para(runs: Vec<Run>, end_rev: i32) -> Para {
    Para { runs, end_rev, end_by: if end_rev == 0 { None } else { by("Asha") }, ..Para::default() }
}

/// "keep +new -old", then a paragraph that joins the next one, then two new paragraphs, a heading, a list and a table.
fn sample() -> Doc {
    let mut d = Doc::new(Vec::new(), Default::default());
    d.rev_author = "Asha".into();
    let mut t = Table { rows: vec![vec!["ab".into(), "plain".into()]], ..Table::default() };
    t.rich.push(((0, 0), vec![para(vec![run("a", 0), run("b", 1), run("gone", 2)], 0)]));
    t.rows[0][0] = "abgone".into();
    let mut table = Para::default();
    table.table = Some(t);
    let mut item = para(vec![run("item one", 2)], 2);
    item.style = PStyle::Bullet;
    let mut item2 = para(vec![run("item two", 0)], 0);
    item2.style = PStyle::Bullet;
    let mut head = para(vec![run("Head", 0), run("line", 2)], 2);
    head.style = PStyle::H2;
    d.paras = vec![
        para(vec![run("keep ", 0), run("new ", 1), run("old", 2)], 0),
        para(vec![run("first ", 0), run("cut", 2)], 2),
        para(vec![run("all of this", 2)], 2),
        para(vec![run("cut ", 2), run("last", 0)], 0),
        para(vec![run("one", 1)], 1),
        para(vec![run("two", 1)], 1),
        head,
        para(vec![run("body", 0)], 0),
        item,
        item2,
        table,
        para(vec![run("end", 0)], 0),
    ];
    d
}

fn shape(ps: &[Para]) -> Vec<String> {
    ps.iter()
        .map(|p| match &p.table {
            Some(t) => format!("[{}]", (0..t.rows[0].len()).map(|c| t.rich_at(0, c).map_or(format!("{{{}}}", t.rows[0][c]), |ps| shape(ps).join("/"))).collect::<Vec<_>>().join("|")),
            None => {
                let mut l: Vec<(i32, String)> = Vec::new();
                for r in &p.runs {
                    match l.last_mut() {
                        Some((v, t)) if *v == r.rev => t.push_str(&r.text),
                        _ => l.push((r.rev, r.text.clone())),
                    }
                }
                let mut s: String = l.iter().map(|(v, t)| ["", "+", "-"][*v as usize].to_string() + "{" + t + "}").collect();
                s.push_str(["", " +¶", " -¶"][p.end_rev as usize]);
                s
            }
        })
        .collect()
}

#[test]
fn docx_and_odt_keep_every_change() {
    let d = sample();
    let want = shape(&d.paras);
    let docx = docx::read(&docx::write(&d), false, true).unwrap();
    assert_eq!(shape(&docx.paras), want);
    let odt = odt::read_kept(&odt::write(&d)).unwrap();
    assert_eq!(shape(&odt.paras), want);
    assert_eq!(odt.paras.iter().map(|p| p.style).collect::<Vec<_>>(), d.paras.iter().map(|p| p.style).collect::<Vec<_>>());
    for d in [&docx, &odt] {
        assert_eq!(d.paras[0].runs[1].by, by("Asha"));
        assert_eq!(d.paras[2].end_by, by("Asha"));
        assert_eq!(d.rev_author, "Asha");
    }
    // A second save changes nothing.
    let again = odt::read_kept(&odt::write(&odt)).unwrap();
    assert_eq!(shape(&again.paras), want);
}

#[test]
fn accept_and_reject_give_the_same_text_from_each_reader() {
    let d = sample();
    let accepted = ["{keep new }", "{first last}", "{one}", "{two}", "{Headbody}", "{item two}", "[{ab}|{plain}]", "{end}"];
    let rejected = ["{keep old}", "{first cut}", "{all of this}", "{cut last}", "{Headline}", "{body}", "{item one}", "{item two}", "[{agone}|{plain}]", "{end}"];
    for (accept, want) in [(true, &accepted[..]), (false, &rejected[..])] {
        assert_eq!(shape(&changes::settle(d.paras.clone(), accept).0), want);
        assert_eq!(shape(&docx::read(&docx::write(&d), !accept, false).unwrap().paras), want);
        let mut e = WordEdit::new(odt::read_kept(&odt::write(&d)).unwrap());
        e.resolve(accept, true);
        assert_eq!(shape(&e.doc.paras), want);
        assert!(!e.any_changes());
        e.undo();
        assert_eq!(shape(&e.doc.paras), shape(&d.paras));
    }
}

#[test]
fn comments_and_bookmarks_stay_at_their_paragraph() {
    let mut d = sample();
    d.bookmarks.push(documents_core::doc::Bookmark { name: "here".into(), para: Some(7) });
    let mut e = WordEdit::new(d);
    e.resolve(true, true);
    assert_eq!(e.doc.bookmarks[0].para, Some(4));
    e.undo();
    assert_eq!(e.doc.bookmarks[0].para, Some(7));
}

fn body(i: usize, off: usize) -> Pos {
    Pos::new(Addr::body(i), off)
}

#[test]
fn typing_marks_the_ends_of_paragraphs() {
    let mut d = Doc::new(Vec::new(), Default::default());
    d.paras = vec![Para::text_para(PStyle::Body, "one two"), Para::text_para(PStyle::Body, "three")];
    let mut e = WordEdit::new(d);
    e.track = true;
    // Enter in the middle: the first part has a new end.
    e.select(body(0, 3), body(0, 3));
    e.enter();
    assert_eq!(shape(&e.doc.paras), ["{one} +¶", "{ two}", "{three}"]);
    // Backspace there takes the new end away.
    e.erase(false, false);
    assert_eq!(shape(&e.doc.paras), ["{one two}", "{three}"]);
    // Backspace at the start of the second paragraph marks an end that was in the file; one more steps over it.
    e.select(body(1, 0), body(1, 0));
    e.erase(false, false);
    assert_eq!(shape(&e.doc.paras), ["{one two} -¶", "{three}"]);
    assert_eq!(e.range().0, body(0, 7));
    e.select(body(1, 0), body(1, 0));
    e.erase(false, false);
    assert_eq!(shape(&e.doc.paras), ["{one two} -¶", "{three}"]);
    assert_eq!(e.range().0, body(0, 7));
    // The change is found as one place, and can be rejected or accepted there.
    e.select(body(0, 0), body(0, 0));
    assert!(e.next_change(true));
    assert_eq!(e.range(), (body(0, 7), body(1, 0)));
    e.resolve(false, false);
    assert_eq!(shape(&e.doc.paras), ["{one two}", "{three}"]);
    e.undo();
    e.select(body(0, 7), body(1, 0));
    e.resolve(true, false);
    assert_eq!(shape(&e.doc.paras), ["{one twothree}"]);
}

#[test]
fn deleting_over_paragraphs_and_typing_lines() {
    let mut d = Doc::new(Vec::new(), Default::default());
    d.paras = ["alpha", "beta", "gamma"].map(|t| Para::text_para(PStyle::Body, t)).to_vec();
    let mut e = WordEdit::new(d);
    e.track = true;
    e.select(body(0, 2), body(2, 1));
    e.delete_selection();
    assert_eq!(shape(&e.doc.paras), ["{al}-{pha} -¶", "-{beta} -¶", "-{g}{amma}"]);
    e.resolve(true, true);
    assert_eq!(shape(&e.doc.paras), ["{alamma}"]);
    e.undo();
    e.resolve(false, true);
    assert_eq!(shape(&e.doc.paras), ["{alpha}", "{beta}", "{gamma}"]);
    e.select(body(1, 4), body(1, 4));
    e.insert("x\ny\nz", Kind::Other);
    assert_eq!(shape(&e.doc.paras), ["{alpha}", "{beta}+{x} +¶", "+{y} +¶", "+{z}", "{gamma}"]);
    e.resolve(false, true);
    assert_eq!(shape(&e.doc.paras), ["{alpha}", "{beta}", "{gamma}"]);
}

#[test]
fn links_and_notes_in_cells_and_changes_stay() {
    let mut d = sample();
    let t = d.paras[10].table.as_mut().unwrap();
    t.rich[0].1[0].runs.push(Run { link: Some("https://example.org/a".into()), ..run("site", 0) });
    t.rows[0][0] = "abgonesite".into();
    d.footnotes = vec!["A note".into()];
    d.paras[0].runs[2].text = "old¹".into();
    let back = docx::read(&docx::write(&d), false, true).unwrap();
    assert_eq!(shape(&back.paras)[0], "{keep }+{new }-{old¹}");
    let cell = back.paras[10].table.as_ref().unwrap().rich_at(0, 0).unwrap();
    assert_eq!(cell[0].runs.last().unwrap().link.as_deref(), Some("https://example.org/a"));
}

/// Writer can also leave deleted text in its place in the document, with an empty region.
#[test]
fn deleted_text_in_its_place_is_read() {
    let info = "<office:change-info><dc:creator>Asha</dc:creator><dc:date>2024-05-01T10:00:00Z</dc:date></office:change-info>";
    let x = format!(
        r#"<?xml version="1.0"?><office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:dc="http://purl.org/dc/elements/1.1/" office:mimetype="application/vnd.oasis.opendocument.text"><office:body><office:text>
<text:tracked-changes><text:changed-region text:id="a"><text:insertion>{info}</text:insertion></text:changed-region><text:changed-region text:id="b"><text:deletion>{info}</text:deletion></text:changed-region></text:tracked-changes>
<text:p>one <text:change-start text:change-id="a"/>new <text:change-start text:change-id="b"/>both</text:p><text:p>x<text:change-end text:change-id="b"/> y<text:change-end text:change-id="a"/> z</text:p>
</office:text></office:body></office:document>"#
    );
    assert_eq!(shape(&odt::read_kept(x.as_bytes()).unwrap().paras), ["{one }+{new }-{both} -¶", "-{x}+{ y}{ z}"]);
    assert_eq!(shape(&odt::read(x.as_bytes(), false).unwrap().paras), ["{one new  y z}"]);
}

/// Writes the sample for a look in another office suite: `VOFFICE_OUT=dir cargo test -- --ignored`.
#[test]
#[ignore = "writes files"]
fn write_the_sample() {
    let Ok(dir) = std::env::var("VOFFICE_OUT") else { return };
    std::fs::write(format!("{dir}/sample.odt"), odt::write(&sample())).unwrap();
    std::fs::write(format!("{dir}/sample.docx"), docx::write(&sample())).unwrap();
}

#[test]
fn changes_that_a_save_drops_are_named() {
    use documents_core::save_loss::{features, PkgKind};
    let x = r#"<w:p><w:pPr><w:pPrChange w:id="1"/></w:pPr><w:ins w:id="2"/></w:p><w:tr><w:trPr><w:ins w:id="3"/></w:trPr></w:tr><mc:Choice><w:txbxContent><w:del w:id="4"/></w:txbxContent></mc:Choice><mc:Fallback><w:txbxContent><w:del w:id="4"/></w:txbxContent></mc:Fallback>"#;
    let e = vec![("word/document.xml".to_string(), x.as_bytes().to_vec()), ("word/footnotes.xml".into(), br#"<w:ins w:id="5"/>"#.to_vec())];
    assert_eq!(features(PkgKind::Docx, &e).get("format_changes"), Some(&4));
}
