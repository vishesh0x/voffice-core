//! Pictures, shapes and text boxes of a text file in their place, and what a save keeps of them.

use documents_core::doc::geo::{Art, Wrap};
use documents_core::doc::{odt, Doc};

const HEAD: &str = r##"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.text"><office:styles><style:default-style style:family="graphic"><style:graphic-properties draw:fill-color="#729fcf" svg:stroke-color="#3465a4"/></style:default-style></office:styles><office:automatic-styles>
<style:page-layout style:name="pm"><style:page-layout-properties fo:page-width="595pt" fo:page-height="842pt" fo:margin="50pt"/></style:page-layout>
<style:style style:name="fr1" style:family="graphic"><style:graphic-properties style:wrap="parallel" style:horizontal-pos="right" style:horizontal-rel="page-content" style:vertical-pos="from-top" style:vertical-rel="paragraph" fo:margin-left="7pt" fo:border="1pt solid #ff0000" fo:background-color="#eeeeee" fo:padding="4pt"/></style:style>
<style:style style:name="fr2" style:family="graphic"><style:graphic-properties style:wrap="none" fo:border-top="2pt solid #00ff00"/></style:style>
<style:style style:name="gr1" style:family="graphic"><style:graphic-properties style:run-through="background" style:wrap="run-through" draw:textarea-vertical-align="middle" fo:padding="3pt"/></style:style>
<style:style style:name="S2" style:family="section"><style:section-properties><style:columns fo:column-count="3" fo:column-gap="12pt"/></style:section-properties></style:style>
<style:style style:name="Hid" style:family="section"><style:section-properties/></style:style></office:automatic-styles><office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm"/></office:master-styles><office:body><office:text>"##;

fn read(body: &str) -> Doc {
    odt::read_whole(format!("{HEAD}{body}</office:text></office:body></office:document>").as_bytes()).unwrap()
}

fn shapes(a: &Art) -> &documents_core::doc::geo::Drawing {
    match a {
        Art::Shapes(d) => d,
        Art::Picture(_) => panic!("a picture"),
    }
}

const BOX: &str = r#"<text:p>Before<draw:frame draw:style-name="fr1" text:anchor-type="paragraph" svg:x="20pt" svg:y="12pt" svg:width="150pt"><draw:text-box fo:min-height="40pt"><text:p>In the box</text:p><text:p>Two</text:p></draw:text-box></draw:frame> after</text:p>"#;

#[test]
fn a_text_box_stands_beside_the_text() {
    let d = read(BOX);
    let check = |d: &Doc| {
        assert_eq!(d.paras.len(), 1);
        let f = &d.paras[0].floats()[0];
        assert_eq!((d.paras[0].text().as_str(), f.w.round(), f.h.round(), f.wrap, f.behind), ("Before after", 150.0, 40.0, Wrap::Square, false));
        assert_eq!((f.x.from, f.x.align, f.y.from, f.y.by.round(), f.room[0].round()), (1, 3, 2, 12.0, 7.0));
        let p = &shapes(&f.art).parts[0];
        assert_eq!(p.text.iter().map(|p| p.text()).collect::<Vec<_>>(), ["In the box", "Two"]);
        assert!(p.grow);
        assert_eq!((p.shape.line, p.shape.line_w.round(), p.insets.map(f32::round)), (Some(0xFFFF_0000_u32 as i32), 1.0, [4.0; 4]));
    };
    check(&d);
    let p = &shapes(&d.paras[0].floats()[0].art).parts[0];
    assert!(p.grow && p.shape.fill == Some(0xFFEE_EEEE_u32 as i32));
    // The same after a save.
    check(&odt::read_whole(&odt::write(&d)).unwrap());
}

#[test]
fn shapes_and_groups_keep_their_text_and_place() {
    let d = read(r##"<text:p><draw:custom-shape draw:style-name="gr1" text:anchor-type="paragraph" svg:x="10pt" svg:y="-5pt" svg:width="100pt" svg:height="50pt"><text:p>Oval</text:p><draw:enhanced-geometry svg:viewBox="0 0 21600 21600" draw:type="ellipse" draw:enhanced-path="U 10800 10800 10800 10800 0 360 Z N"/></draw:custom-shape>A<draw:g text:anchor-type="as-char"><draw:rect svg:x="0pt" svg:y="0pt" svg:width="20pt" svg:height="10pt"/><draw:line svg:x1="20pt" svg:y1="0pt" svg:x2="40pt" svg:y2="20pt"/></draw:g></text:p><text:p>B<draw:frame draw:style-name="fr2" text:anchor-type="as-char" svg:width="30pt" svg:height="20pt"><draw:text-box><text:p/></draw:text-box></draw:frame></text:p>"##);
    let f = &d.paras[0].floats()[0];
    let oval = &shapes(&f.art).parts[0];
    assert!(f.behind && oval.text[0].text() == "Oval" && oval.anchor == 1 && (f.x.by, f.y.by) == (10.0, -5.0));
    let group = d.paras[0].runs.iter().find_map(|r| r.art.as_ref()).unwrap();
    assert_eq!((group.w.round(), group.h.round(), shapes(&group.art).parts.len()), (40.0, 20.0, 2));
    // One line at the top of an empty frame.
    let line = d.paras[1].runs.iter().find_map(|r| r.art.as_ref()).unwrap();
    let parts = &shapes(&line.art).parts;
    assert!(parts.iter().any(|p| p.shape.line_w == 2.0 && p.shape.h == 0.0) && parts.iter().all(|p| p.text.is_empty()));
}

#[test]
fn a_section_has_its_columns_and_a_hidden_table_is_hidden() {
    let d = read(r#"<text:p>One</text:p><text:section text:style-name="S2" text:name="A"><text:p>Two</text:p></text:section><text:section text:style-name="Hid" text:name="B" text:display="none"><table:table><table:table-row><table:table-cell><text:p>x</text:p></table:table-cell></table:table-row></table:table></text:section>"#);
    let r = d.paras[1].region.as_ref().unwrap();
    assert_eq!((r.cols, r.gap, d.looks.page.left), (3, 12.0, 50.0));
    assert!(d.paras[2].is_hidden() && !d.paras[1].is_hidden());
    // The plain reader still gives text boxes as paragraphs.
    let plain = odt::read(format!("{HEAD}{BOX}</office:text></office:body></office:document>").as_bytes(), false).unwrap();
    assert!(plain.paras.iter().any(|p| p.text_box.is_some()) && plain.paras[0].floats().is_empty());
}
