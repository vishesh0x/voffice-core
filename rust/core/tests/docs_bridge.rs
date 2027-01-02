//! The copy between the app's document (`doc::Doc`) and the word processor model (`docs::Document`).

use documents_core::doc as d;
use documents_core::docs::bridge::{from_doc, to_doc};
use documents_core::docs::*;

fn sample() -> d::Doc {
    let mut paras = Vec::new();
    paras.push(d::Para::text_para(d::PStyle::Title, "Report"));
    let mut p = d::Para::new(
        d::PStyle::Body,
        vec![
            d::Run::plain("Plain, "),
            d::Run { text: "bold red".into(), b: true, color: 0xFFFF0000u32 as i32, size: 14.0, ..Default::default() },
            d::Run { text: " link".into(), u: true, link: Some("https://example.com".into()), ..Default::default() },
            d::Run { text: "2".into(), va: 1, ..Default::default() },
            d::Run { text: " gone".into(), rev: 2, strike: true, hl: 0xFFFFFF00u32 as i32, ..Default::default() },
        ],
    );
    p.align = 3;
    p.before = Some(6.0);
    p.line = Some(1.5);
    p.indent = 18.0;
    p.first_line = -9.0;
    paras.push(p);
    let mut h = d::Para::text_para(d::PStyle::H2, "Part two");
    h.page_break = true;
    paras.push(h);
    let mut b = d::Para::text_para(d::PStyle::Bullet, "Nested item");
    b.level = 2;
    paras.push(b);
    let mut own = d::Para::text_para(d::PStyle::Body, "File style");
    own.style_id = Some("Caption".into());
    paras.push(own);
    let mut t = d::Para::default();
    let mut table = d::Table::new(vec![vec!["a".into(), "b".into()], vec!["c".into(), "d\ne".into()]], true, Some(vec![2.0, 1.0]));
    table.rich.push(((0, 1), vec![d::Para::new(d::PStyle::Body, vec![d::Run { text: "b".into(), i: true, ..Default::default() }])]));
    t.table = Some(table);
    paras.push(t);
    let mut img = d::Para::default();
    img.image = Some(d::Image { bytes: vec![1, 2, 3], ext: "png".into(), w: 40, h: 20, frac: 0.5, crop_l: 0.0, crop_t: 0.0, crop_r: 0.0, crop_b: 0.0, rotation: 0, wrap: 0 });
    paras.push(img);
    let mut looks = d::Looks::default_looks();
    looks.page.w = 612.0;
    looks.page.h = 792.0;
    looks.page.cols = 2;
    let mut doc = d::Doc::new(paras, looks);
    doc.header = "Head".into();
    doc.footer = "Page {PAGE}".into();
    doc.first_page = true;
    doc.first_header = "Cover".into();
    doc.watermark = "DRAFT".into();
    doc.footnotes = vec!["A note.".into()];
    doc.comments = vec![
        d::Comment { author: "Ana".into(), date: "2026-12-17".into(), text: "Check".into(), para: Some(1), quote: "bold".into(), ..Default::default() },
        d::Comment { author: "Ben".into(), date: String::new(), text: "General".into(), para: None, quote: String::new(), ..Default::default() },
    ];
    doc.tracked_changes = 1;
    doc.rev_author = "Ana".into();
    doc
}

#[test]
fn round_trip_keeps_the_document() {
    let doc = sample();
    let back = to_doc(&from_doc(&doc), Some(&doc));
    assert_eq!(back.paras.len(), doc.paras.len());
    for (a, b) in doc.paras.iter().zip(&back.paras) {
        assert_eq!(a, b);
    }
    assert_eq!(back, doc);
}

#[test]
fn blocks_match_paragraph_indexes() {
    let doc = sample();
    let m = from_doc(&doc);
    assert_eq!(m.blocks.len(), doc.paras.len());
    assert!(matches!(&m.blocks[0], Block::Para(p) if p.style == ParaStyle::Title));
    assert!(matches!(&m.blocks[2], Block::Para(p) if p.style == ParaStyle::Heading(2) && p.page_break_before));
    assert!(matches!(&m.blocks[4], Block::Para(p) if p.style == ParaStyle::Custom("Caption".into())));
    let Block::Table(t) = &m.blocks[5] else { panic!("table") };
    assert_eq!(t.rows[1].cells[1].paras.len(), 2, "a line break in a plain cell is two paragraphs");
    assert!(t.rows[0].cells[1].paras[0].runs[0].italic);
    assert!(matches!(&m.blocks[6], Block::Image(i) if i.width_px == 40 && i.frac == 0.5));
    assert_eq!(m.comments[0].anchor, 1);
    assert_eq!(m.header.first.as_deref(), Some("Cover"));
    assert_eq!(m.footer.first.as_deref(), Some(""));
    assert_eq!(m.page.columns, 2);
}

#[test]
fn features_doc_cannot_hold_map_to_the_nearest() {
    let mut m = Document::default();
    m.blocks.push(Block::Para(Paragraph {
        style: ParaStyle::Heading(6),
        runs: vec![Run { text: "x".into(), underline: Underline::Wavy, double_strike: true, ..Default::default() }],
        ..Default::default()
    }));
    m.blocks.push(Block::Section(PageSetup { width: 842.0, height: 595.0, ..Default::default() }));
    m.blocks.push(Block::Equation("x^2".into()));
    m.comments.push(Comment { text: "first".into(), anchor: 0, ..Default::default() });
    m.comments.push(Comment { text: "reply".into(), anchor: 0, parent: Some(0), resolved: true, ..Default::default() });
    let d = to_doc(&m, None);
    assert_eq!(d.paras.len(), 2);
    assert_eq!(d.paras[0].style, d::PStyle::H6);
    // Doc holds a double strikethrough of its own now.
    assert!(d.paras[0].runs[0].u && d.paras[0].runs[0].double_strike && !d.paras[0].runs[0].strike);
    assert_eq!(d.paras[0].runs[0].u_style, 3, "wavy underline keeps its kind");
    // Doc holds the page of each section: the paragraph that ends one has it, and the last one is that of the document.
    assert!(d.paras[0].section_break && !d.paras[1].section_break);
    assert_eq!(d.paras[0].section_page.as_ref().map(|p| (p.w, p.h)), Some((m.page.width, m.page.height)));
    assert_eq!((d.looks.page.w, d.looks.page.h), (842.0, 595.0));
    assert_eq!(d.paras[1].style, d::PStyle::Code);
    assert_eq!(d.comments.len(), 2, "replies are kept");
    assert_eq!((d.comments[1].parent, d.comments[1].done), (Some(0), true));
    assert_eq!(from_doc(&d).comments[1].parent, Some(0));
    // A comment anchored past the end has no paragraph.
    m.comments = vec![Comment { text: "far".into(), anchor: 99, ..Default::default() }];
    assert_eq!(to_doc(&m, None).comments[0].para, None);
}

#[test]
fn html_of_the_app_document() {
    let html = documents_core::docs::html::to_html(&from_doc(&sample()), false);
    assert!(html.contains("Report"));
    assert!(html.contains("https://example.com"));
}
