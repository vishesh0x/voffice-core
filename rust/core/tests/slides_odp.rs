//! Presentations of LibreOffice: shapes, text, tables, fields and charts as their styles say.

use documents_core::slides::model::Deck;
use documents_core::slides::odp;
use documents_core::slides::style::Fill;

const HEAD: &str = r##"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.presentation">
<office:font-face-decls><style:font-face style:name="F1" svg:font-family="'Noto Sans', sans"/></office:font-face-decls>
<office:styles><draw:gradient draw:name="G" draw:style="linear" draw:start-color="#ff0000" draw:end-color="#0000ff" draw:angle="0deg" draw:border="50%"/><draw:opacity draw:name="O" draw:style="linear" draw:start="100%" draw:end="0%"/>
<style:default-style style:family="graphic"><style:graphic-properties draw:fill-color="#729fcf" svg:stroke-color="#3465a4" fo:wrap-option="no-wrap"/><style:text-properties fo:font-size="18pt" style:font-name="F1"/></style:default-style>
<style:style style:name="M-outline1" style:family="presentation"><style:graphic-properties draw:fill="none" draw:stroke="none"><text:list-style style:name="M-outline1"><text:list-level-style-bullet text:level="1" text:bullet-char="●"><style:list-level-properties text:space-before="10pt" text:min-label-width="20pt"/><style:text-properties fo:font-family="OpenSymbol" fo:font-size="45%"/></text:list-level-style-bullet></text:list-style></style:graphic-properties><style:text-properties fo:font-size="32pt"/></style:style>
<style:style style:name="M-outline2" style:family="presentation" style:parent-style-name="M-outline1"><style:text-properties fo:font-size="28pt"/></style:style></office:styles>
<office:automatic-styles><style:page-layout style:name="PM"><style:page-layout-properties fo:page-width="720pt" fo:page-height="540pt"/></style:page-layout>
<style:style style:name="dp" style:family="drawing-page"><style:drawing-page-properties presentation:display-footer="true" presentation:display-page-number="true"/></style:style><number:date-style style:name="D9"><number:year number:style="long"/><number:text>/</number:text><number:month number:style="long"/><number:text>/</number:text><number:day number:style="long"/></number:date-style>
<style:style style:name="g1" style:family="graphic"><style:graphic-properties draw:fill="gradient" draw:fill-gradient-name="G" draw:opacity-name="O" draw:stroke="none" fo:padding="5pt" draw:textarea-vertical-align="middle" fo:wrap-option="wrap"/></style:style>
<style:style style:name="g0" style:family="graphic"><style:graphic-properties draw:fill="none" draw:stroke="none"/></style:style>
<style:style style:name="p1" style:family="presentation" style:parent-style-name="M-outline1"/>
<style:style style:name="P1" style:family="paragraph"><style:paragraph-properties fo:margin-left="6pt" fo:margin-top="4pt" fo:line-height="80%" fo:text-align="end" style:font-independent-line-spacing="true"><style:tab-stops><style:tab-stop style:position="50pt" style:type="right"/></style:tab-stops></style:paragraph-properties></style:style>
<style:style style:name="T1" style:family="text"><style:text-properties fo:color="#00ff00" loext:opacity="50%" fo:font-weight="bold" fo:font-size="50%" style:text-position="super 58%"/></style:style>
<style:style style:name="ro" style:family="table-row"><style:table-row-properties style:row-height="30pt"/></style:style>
<style:style style:name="co" style:family="table-column"><style:table-column-properties style:column-width="100pt"/></style:style>
<style:style style:name="ce" style:family="table-cell"><loext:graphic-properties draw:fill="solid" draw:fill-color="#112233" fo:padding="3pt"/><style:paragraph-properties fo:border="2pt solid #ff0000"/></style:style></office:automatic-styles>
<office:master-styles><style:master-page style:name="M" style:page-layout-name="PM" draw:style-name="dp"><draw:frame draw:style-name="g0" svg:x="0pt" svg:y="500pt" svg:width="100pt" svg:height="20pt" presentation:class="footer"><draw:text-box><text:p><presentation:footer/></text:p></draw:text-box></draw:frame><draw:frame draw:style-name="g0" svg:x="600pt" svg:y="500pt" svg:width="100pt" svg:height="20pt" presentation:class="page-number"><draw:text-box><text:p>No. <text:page-number>&lt;number&gt;</text:page-number></text:p></draw:text-box></draw:frame><draw:frame draw:style-name="g0" svg:x="0pt" svg:y="0pt" svg:width="100pt" svg:height="20pt" presentation:class="title"><draw:text-box><text:p>Click here</text:p></draw:text-box></draw:frame></style:master-page></office:master-styles><office:body><office:presentation><presentation:footer-decl presentation:name="f1">Our foot</presentation:footer-decl>"##;

fn deck(body: &str) -> Deck {
    let xml = format!("{HEAD}<draw:page draw:name=\"a\" draw:style-name=\"dp\" draw:master-page-name=\"M\" presentation:use-footer-name=\"f1\">{body}</draw:page></office:presentation></office:body></office:document>");
    odp::read(xml.as_bytes()).unwrap()
}

#[test]
fn the_edge_of_a_slide_shows_its_own_words() {
    let d = deck("");
    let words: Vec<&str> = d.slides[0].shapes.iter().flat_map(|s| &s.lines).map(|l| l.text.as_str()).collect();
    assert_eq!(words, ["Our foot", "No. 1"]);
}

#[test]
fn a_turned_shape_has_its_fill_steps_and_text_place() {
    let d = deck(r#"<draw:custom-shape draw:style-name="g1" svg:width="100pt" svg:height="50pt" draw:transform="rotate (-1.5707963267949) translate (200pt 100pt)"><text:p>Hi</text:p><draw:enhanced-geometry svg:viewBox="0 0 10 10" draw:text-areas="0 0 5 10" draw:type="non-primitive" draw:enhanced-path="M 0 0 L 10 0 10 10 Z N"/></draw:custom-shape>
<draw:custom-shape svg:width="100pt" svg:height="50pt"><draw:enhanced-geometry draw:type="ooxml-roundRect" draw:modifiers="30000" draw:enhanced-path="M 0 0 L 1 1"/></draw:custom-shape><draw:rect drawooo:display="none" svg:width="9pt" svg:height="9pt"/>"#);
    let s = &d.slides[0].shapes;
    let (a, b) = (&s[2], &s[3]);
    assert_eq!(s.len(), 4);
    assert!((a.rotation - 90.0).abs() < 0.01 && a.geom.starts_with("cust:11 M 0 0 L 1 0"));
    assert!((a.x * 720.0 - 125.0).abs() < 0.1 && (a.y * 540.0 - 125.0).abs() < 0.1, "{} {}", a.x * 720.0, a.y * 540.0);
    assert_eq!((a.text_box, a.anchor, a.insets.clone(), a.wrap), (Some([0.0, 0.0, 0.5, 1.0]), 1, vec![5.0; 4], true));
    let Some(Fill::Linear { angle_deg, stops }) = &a.look.as_ref().unwrap().fill else { panic!("{:?}", a.look) };
    // The first colour keeps the half that the border takes; the opacity goes down over all of it.
    assert_eq!(*angle_deg, 90.0);
    assert_eq!((stops[0], stops[stops.len() - 1]), ((0.0, 0xFFFF_0000), (1.0, 0x0000_00FF)));
    assert!(stops.contains(&(0.5, 0x80FF_0000)), "{stops:x?}");
    assert_eq!((b.geom.as_str(), b.adj.clone(), b.wrap), ("roundRect", vec![30_000.0], false));
    // A shape without a style has the default colours.
    assert_eq!((b.fill, b.line), (Some(0xFF72_9FCF_u32 as i32), Some(0xFF34_65A4_u32 as i32)));
}

#[test]
fn text_has_the_looks_and_measures_of_its_styles() {
    let d = deck(r#"<draw:frame presentation:style-name="p1" presentation:class="outline" svg:width="300pt" svg:height="200pt"><draw:text-box><text:list text:style-name="M-outline1"><text:list-item><text:p text:style-name="P1">One<text:span text:style-name="T1">two</text:span></text:p><text:list><text:list-item><text:p>Deep</text:p></text:list-item></text:list></text:list-item></text:list><text:p>Plain</text:p></draw:text-box></draw:frame>"#);
    let l = &d.slides[0].shapes[2].lines;
    let p = l[0].para.as_ref().unwrap();
    assert_eq!((p.margin, p.indent, p.even, p.tabs.clone(), p.mark_size), (36.0, -20.0, true, vec![(86.0, 2)], 0.45));
    assert_eq!((l[0].bullet, l[0].bullet_char.as_str(), l[0].align, l[0].spacing, l[0].space_before), (true, "●", 2, 0.8, 4.0));
    let r = &l[0].runs;
    assert_eq!((r[0].end, r[0].size_pt, r[0].font.as_deref()), (3, 32.0, Some("Noto Sans")));
    assert_eq!((r[1].size_pt, r[1].bold, r[1].rise, r[1].color), (16.0, true, 33, Some(0x8000_FF00_u32 as i32)));
    assert_eq!((l[1].level, l[1].size_pt, l[2].bullet, l[2].size_pt), (1, 28.0, false, 32.0));
}

#[test]
fn a_table_has_its_sizes_merges_and_lines() {
    let d = deck(r#"<draw:frame svg:width="200pt" svg:height="60pt"><table:table><table:table-column table:style-name="co" table:number-columns-repeated="2"/><table:table-row table:style-name="ro" table:default-cell-style-name="ce"><table:table-cell table:number-columns-spanned="2"><text:p>Wide</text:p></table:table-cell><table:covered-table-cell/></table:table-row><table:table-row table:style-name="ro"><table:table-cell table:number-columns-repeated="2"/></table:table-row></table:table></draw:frame>"#);
    let s = &d.slides[0].shapes[2];
    let g = s.grid.as_ref().unwrap();
    assert_eq!((g.cols.clone(), g.rows.clone()), (vec![100.0; 2], vec![30.0; 2]));
    let c = &g.cells[0][0];
    assert_eq!((c.span, g.cells[0][1].span, c.insets, c.fill.clone()), ((2, 1), (0, 0), [3.0; 4], Some(Fill::Solid(0xFF11_2233))));
    let e = c.edges[2].as_ref().unwrap();
    assert_eq!((e.width_pt, e.color, c.lines[0].text.as_str()), (2.0, Some(0xFFFF_0000), "Wide"));
    assert_eq!(s.table.as_ref().unwrap()[0], ["Wide", ""]);
}

#[test]
fn dates_that_are_not_fixed_show_today() {
    let head = HEAD
        .replace("presentation:display-footer=", "presentation:display-date-time=\"true\" presentation:display-footer=")
        .replace("presentation:class=\"footer\"><draw:text-box><text:p>", "presentation:class=\"date-time\"><draw:text-box><text:p>Date <presentation:date-time/>")
        + "<presentation:date-time-decl presentation:name=\"d1\" presentation:source=\"current-date\" style:data-style-name=\"D9\"/>";
    let d = odp::read(format!(
        r#"{head}<draw:page draw:name="a" draw:style-name="dp" draw:master-page-name="M" presentation:use-date-time-name="d1"><draw:frame svg:width="300pt" svg:height="200pt"><draw:text-box><text:p>On <text:date style:data-style-name="D9" text:date-value="2001-02-03">old</text:date></text:p><text:p><text:date text:fixed="true" style:data-style-name="D9" text:date-value="2001-02-03">3.2.2001</text:date></text:p><text:p><text:date>no style</text:date></text:p></draw:text-box></draw:frame></draw:page></office:presentation></office:body></office:document>"#
    ).as_bytes()).unwrap();
    let t = documents_core::office_more::Day::today();
    let today = format!("{}/{:02}/{:02}", t.year, t.month, t.day);
    let texts: Vec<String> = d.slides[0].shapes.iter().flat_map(|s| s.lines.iter().map(|l| l.text.clone())).collect();
    for want in [format!("On {today}"), "3.2.2001".into(), "no style".into(), format!("Date {today}")] {
        assert!(texts.contains(&want), "{want}: {texts:?}");
    }
}
