//! Presentations of LibreOffice: backgrounds, pictures that fill, holes, sides, charts and lines as LibreOffice draws them.

use documents_core::slides::geom::{cut_for_heads, outline, PathCmd};
use documents_core::slides::model::{Deck, SShape};
use documents_core::slides::odp;
use documents_core::slides::style::Fill;
use std::io::Write;

/// A picture of 2 × 1 points, one red and one black, that says 72 points for each inch (2835 for each metre).
fn png() -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut part = |t: &[u8], d: &[u8]| {
        b.extend((d.len() as u32).to_be_bytes());
        b.extend(t);
        b.extend(d);
        b.extend([0; 4]);
    };
    part(b"IHDR", &[0, 0, 0, 2, 0, 0, 0, 1, 8, 2, 0, 0, 0]);
    part(b"pHYs", &[0, 0, 11, 19, 0, 0, 11, 19, 1]);
    // One stored block: the row with its filter byte 0.
    part(b"IDAT", &[0x78, 0x01, 0x01, 7, 0, 248, 255, 0, 255, 0, 0, 0, 0, 0, 0x02, 0xFF, 0x01, 0x00]);
    part(b"IEND", &[]);
    b
}

const NS: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" office:version="1.3""#;

/// A file with one page of 720 × 540 points that has free borders of 36 points at the left and at the right.
fn deck(generator: &str, defs: &str, master: &str, styles: &str, page: &str, more: &[(&str, &str)]) -> Deck {
    let styles_xml = format!(
        r##"<office:document-styles {NS}><office:styles>{defs}<draw:fill-image draw:name="Pic" xlink:href="Pictures/a.png"/><style:default-style style:family="graphic"><style:graphic-properties draw:fill-color="#729fcf"/></style:default-style></office:styles>
<office:automatic-styles><style:page-layout style:name="PM"><style:page-layout-properties fo:page-width="720pt" fo:page-height="540pt" fo:margin-left="36pt" fo:margin-right="36pt"/></style:page-layout>
<style:style style:name="dp1" style:family="drawing-page">{master}</style:style></office:automatic-styles>
<office:master-styles><style:master-page style:name="M" style:page-layout-name="PM" draw:style-name="dp1"/></office:master-styles></office:document-styles>"##
    );
    let content = format!(
        r##"<office:document-content {NS}><office:automatic-styles>{styles}</office:automatic-styles><office:body><office:presentation><draw:page draw:name="First" draw:style-name="dp1" draw:master-page-name="M">{page}</draw:page></office:presentation></office:body></office:document-content>"##
    );
    let meta = format!("<office:document-meta {NS}><office:meta><meta:generator>{generator}</meta:generator></office:meta></office:document-meta>");
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    let mut put = |n: &str, d: &[u8]| {
        z.start_file(n, o).unwrap();
        z.write_all(d).unwrap();
    };
    put("mimetype", b"application/vnd.oasis.opendocument.presentation");
    put("content.xml", content.as_bytes());
    put("styles.xml", styles_xml.as_bytes());
    put("meta.xml", meta.as_bytes());
    put("Pictures/a.png", &png());
    more.iter().for_each(|(n, d)| put(n, d.as_bytes()));
    odp::read(&z.finish().unwrap().into_inner()).unwrap()
}

const LIBRE: &str = "LibreOffice/7.4.2$Linux_X86_64";
const PAGE: &str = r#"<style:style style:name="dp1" style:family="drawing-page"><style:drawing-page-properties presentation:background-visible="true"/></style:style>"#;

fn back(generator: &str, master: &str) -> (Option<i32>, Option<SShape>) {
    // The page and the master have styles of the same name in the two parts of the file.
    let d = deck(generator, r##"<draw:gradient draw:name="G" draw:style="linear" draw:start-color="#ff0000" draw:end-color="#0000ff"/>"##, master, PAGE, "", &[]);
    (d.slides[0].bg, d.slides[0].shapes.first().cloned())
}

#[test]
fn the_background_of_a_master_page() {
    let p = |a: &str| format!("<style:drawing-page-properties draw:background-size=\"border\" {a}/>");
    // The usual fill is a colour that LibreOffice does not write; other programs mean no fill.
    let (bg, s) = back(LIBRE, &p(""));
    let s = s.unwrap();
    assert_eq!((bg, s.fill), (None, Some(0xFF72_9FCF_u32 as i32)));
    // The borders stay free.
    assert!((s.x - 0.05).abs() < 1e-4 && (s.w - 0.9).abs() < 1e-4 && s.y == 0.0 && s.h == 1.0, "{} {}", s.x, s.w);
    assert_eq!(back("Other", &p("")).0, None);
    assert!(back("Other", &p("")).1.is_none() && back(LIBRE, &p(r#"draw:fill="none""#)).1.is_none());
    // Without the free borders a plain colour is the background itself, on white where light goes through.
    let whole = |a: &str| back(LIBRE, &format!("<style:drawing-page-properties {a}/>"));
    assert_eq!(whole(r##"draw:fill="solid" draw:fill-color="#000000""##).0, Some(0xFF00_0000_u32 as i32));
    assert_eq!(whole(r##"draw:fill="solid" draw:fill-color="#000000" draw:opacity="0%""##).0, Some(-1));
    assert!(matches!(whole(r#"draw:fill="gradient" draw:fill-gradient-name="G""#).1.unwrap().look.unwrap().fill, Some(Fill::Linear { .. })));
    // A picture: over all of the page, or once at its place.
    assert!(whole(r#"draw:fill="bitmap" draw:fill-image-name="Pic" style:repeat="stretch""#).1.unwrap().tile.is_none());
    let one = whole(r#"draw:fill="bitmap" draw:fill-image-name="Pic" style:repeat="no-repeat" draw:fill-image-width="72pt" draw:fill-image-height="54pt" draw:fill-image-ref-point="bottom-right""#).1.unwrap();
    assert!(one.tile.is_none() && (one.x - 0.9).abs() < 1e-4 && (one.y - 0.9).abs() < 1e-4 && (one.w - 0.1).abs() < 1e-4);
}

fn shape(defs: &str, props: &str, body: &str) -> SShape {
    let styles = format!("{PAGE}<style:style style:name=\"g\" style:family=\"graphic\"><style:graphic-properties {props}/></style:style>");
    let d = deck(LIBRE, defs, r#"<style:drawing-page-properties draw:fill="none"/>"#, &styles, body, &[]);
    d.slides[0].shapes[0].clone()
}

#[test]
fn a_picture_that_fills_a_shape_counts_from_the_shape() {
    let b = r#"<draw:rect draw:style-name="g" svg:x="0pt" svg:y="0pt" svg:width="200pt" svg:height="100pt"/>"#;
    let t = shape("", r#"draw:fill="bitmap" draw:fill-image-name="Pic" style:repeat="repeat" draw:fill-image-width="50%" draw:fill-image-height="20%" draw:fill-image-ref-point="top-left" draw:fill-image-ref-point-x="10%""#, b).tile.unwrap();
    assert_eq!((t.w, t.h, t.dx, t.dy, t.align), (100.0, 20.0, 10.0, 0.0, (0, 0)));
    // Without a size the copies have the one of the picture: 72 points for each inch here.
    let t = shape("", r#"draw:fill="bitmap" draw:fill-image-name="Pic" style:repeat="repeat""#, b).tile.unwrap();
    assert!((t.w - 2.0).abs() < 0.01 && (t.h - 1.0).abs() < 0.01, "{} {}", t.w, t.h);
}

#[test]
fn a_cropped_picture_counts_in_its_own_size() {
    let f = r#"<draw:frame draw:style-name="g" svg:x="0pt" svg:y="0pt" svg:width="200pt" svg:height="100pt"><draw:image xlink:href="Pictures/a.png"/></draw:frame>"#;
    let c = shape("", r#"fo:clip="rect(0.5pt, 1pt, 0pt, 0pt)""#, f).crop.unwrap();
    assert!((c.top - 0.5).abs() < 0.01 && (c.right - 0.5).abs() < 0.01 && c.left == 0.0 && c.bottom == 0.0, "{c:?}");
    // A picture that is only linked and not there is an empty place, not a grey box.
    assert!(shape("", "", &f.replace("Pictures/a.png", "../gone.png")).fill.is_none());
}

#[test]
fn mirrored_shapes_turn_the_other_way() {
    let e = |m: &str| {
        let b = format!(r#"<draw:custom-shape draw:style-name="g" svg:width="100pt" svg:height="50pt" draw:transform="rotate (-0.5235987755983) translate (200pt 100pt)"><draw:enhanced-geometry svg:viewBox="0 0 10 10" {m} draw:enhanced-path="M 0 0 L 10 0 10 10 Z N"/></draw:custom-shape>"#);
        shape("", "", &b).rotation.rem_euclid(360.0).round()
    };
    assert_eq!((e(""), e(r#"draw:mirror-horizontal="true""#), e(r#"draw:mirror-horizontal="true" draw:mirror-vertical="true""#)), (30.0, 330.0, 30.0));
}

#[test]
fn a_field_shows_the_name_of_the_page() {
    let s = shape("", "", r#"<draw:frame draw:style-name="g" svg:width="100pt" svg:height="50pt"><draw:text-box><text:p><text:page-name>x</text:page-name></text:p></draw:text-box></draw:frame>"#);
    assert_eq!(s.lines[0].text, "First");
}

const CHART: &str = r##"<office:document-content><office:automatic-styles>
<style:style style:name="c" style:family="chart"><style:graphic-properties draw:fill="gradient" draw:fill-gradient-name="G"/></style:style>
<style:style style:name="y" style:family="chart"><style:chart-properties chart:reverse-direction="TURN"/></style:style>
<style:style style:name="s" style:family="chart"><style:graphic-properties draw:fill="bitmap" draw:fill-image-name="P" draw:fill-color="#123456"/></style:style>
<style:style style:name="p" style:family="chart"><style:graphic-properties draw:fill="gradient" draw:fill-gradient-name="G" draw:opacity="50%"/></style:style></office:automatic-styles><office:body><office:chart>
<chart:chart svg:width="100pt" svg:height="50pt" chart:class="chart:circle" chart:style-name="c"><chart:plot-area><chart:axis chart:dimension="y" chart:name="primary-y" chart:style-name="y"/>
<chart:series chart:style-name="s" chart:values-cell-range-address="local-table.$B$2:.$B$3"><chart:data-point/><chart:data-point chart:style-name="p"/></chart:series></chart:plot-area>
<table:table><table:table-row><table:table-cell/><table:table-cell><text:p>One</text:p></table:table-cell></table:table-row><table:table-row><table:table-cell><text:p>a</text:p></table:table-cell><table:table-cell office:value="3"/></table:table-row><table:table-row><table:table-cell><text:p>b</text:p></table:table-cell><table:table-cell office:value="1"/></table:table-row></table:table></chart:chart></office:chart></office:body></office:document-content>"##;

#[test]
fn a_chart_has_the_nearest_colours_of_its_fills_and_the_way_of_its_pie() {
    use documents_core::plot::Ink;
    let styles = r##"<office:document-styles><office:styles><draw:gradient draw:name="G" draw:style="linear" draw:start-color="#ff0000" draw:end-color="#0000ff"/><draw:fill-image draw:name="P" xlink:href="../Pictures/a.png"/><draw:fill-image draw:name="Q" xlink:href="b.png"/></office:styles></office:document-styles>"##;
    let read = |turn: &str| {
        let f = r#"<draw:frame svg:width="200pt" svg:height="100pt"><draw:object xlink:href="./Object 1"/></draw:frame>"#;
        let d = deck(LIBRE, "", r#"<style:drawing-page-properties draw:fill="none"/>"#, PAGE, f, &[("Object 1/content.xml", &CHART.replace("TURN", turn)), ("Object 1/styles.xml", styles)]);
        d.slides[0].shapes[0].clone()
    };
    let s = read("false");
    // The gradient behind the chart is drawn as it is.
    assert!(matches!(s.look.as_ref().unwrap().fill, Some(Fill::Linear { .. })));
    let p = s.chart.unwrap().look.unwrap();
    assert_eq!(p.back, Ink::None);
    let g = &p.groups[0];
    // A picture outside the object is not found: the colour stands for it. Half of the gradient's middle shows.
    assert_eq!((g.series[0].fill.clone(), g.series[0].points.last().copied()), (Ink::Own(0xFF12_3456), Some((1, 0x8080_0080))));
    assert!(g.ccw && !p.val.reversed);
    assert!(!read("true").chart.unwrap().look.unwrap().groups[0].ccw);
}

#[test]
fn a_line_stops_in_its_arrow_head() {
    let line = |head: u8, tail: u8, cmds: Vec<PathCmd>| {
        let mut p = outline("rect", 1.0, 1.0, &[]).paths.remove(0);
        p.cmds = cmds;
        cut_for_heads(&p, head, tail, 4.0).cmds
    };
    let l = vec![PathCmd::Move(0.0, 0.0), PathCmd::Line(100.0, 0.0)];
    // A triangle is 12 points long on a line of 4 points: the line goes to the middle of it.
    assert_eq!(line(0, 1, l.clone()), [PathCmd::Move(0.0, 0.0), PathCmd::Line(94.0, 0.0)]);
    assert_eq!(line(1, 0, l.clone()), [PathCmd::Move(6.0, 0.0), PathCmd::Line(100.0, 0.0)]);
    // No head, a diamond, an oval and an open arrow leave the line as it is.
    assert!([0, 3, 4].iter().all(|k| line(*k, *k, l.clone()) == l));
    // A curve is cut along its end; a line that is shorter than its heads keeps a little.
    let c = line(0, 1, vec![PathCmd::Move(0.0, 0.0), PathCmd::Cubic(0.0, 50.0, 50.0, 100.0, 100.0, 100.0)]);
    assert!(matches!(c[1], PathCmd::Cubic(_, _, _, _, x, y) if (x - 94.0).abs() < 1.0 && (y - 100.0).abs() < 1.0), "{c:?}");
    let s = line(1, 1, vec![PathCmd::Move(0.0, 0.0), PathCmd::Line(8.0, 0.0)]);
    assert!(matches!((s[0], s[1]), (PathCmd::Move(a, _), PathCmd::Line(b, _)) if a < b), "{s:?}");
    // A figure that is closed has no ends.
    let closed = vec![PathCmd::Move(0.0, 0.0), PathCmd::Line(100.0, 0.0), PathCmd::Line(100.0, 9.0), PathCmd::Close];
    assert_eq!(line(1, 1, closed.clone()), closed);
}
