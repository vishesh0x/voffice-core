//! The place of text, lists, tables and headers in an .odt: read as LibreOffice shows it, and the same after a save.
use documents_core::doc::geo::{self, LineRule, StopKind, PIC};
use documents_core::doc::{odt, Doc, Para};
use std::io::{Cursor, Read, Write};

const NS: &str = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
    xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" \
    xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" \
    xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" \
    xmlns:loext=\"urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0\"";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\nIDATx\x9cc\0\x01\0\0\x05\0\x01\r\n-\xb4\0\0\0\0IEND\xaeB`\x82";

fn frame(w: u32, h: u32) -> String {
    format!(
        "<draw:frame draw:name=\"logo\" text:anchor-type=\"as-char\" svg:width=\"{w}pt\" svg:height=\"{h}pt\">\
         <draw:image xlink:href=\"Pictures/p.png\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/></draw:frame>"
    )
}

fn file(automatic: &str, body: &str, header: &str, settings: &str) -> Vec<u8> {
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>";
    let parts: Vec<(&str, Vec<u8>)> = vec![
        ("mimetype", b"application/vnd.oasis.opendocument.text".to_vec()),
        ("Pictures/p.png", PNG.to_vec()),
        (
            "settings.xml",
            format!(
                "{head}<office:document-settings {NS} xmlns:config=\"urn:oasis:names:tc:opendocument:xmlns:config:1.0\"><office:settings>\
                 <config:config-item-set config:name=\"ooo:configuration-settings\">{settings}</config:config-item-set></office:settings></office:document-settings>"
            )
            .into(),
        ),
        (
            "styles.xml",
            format!(
                "{head}<office:document-styles {NS}><office:styles>\
                 <style:default-style style:family=\"paragraph\"><style:paragraph-properties style:tab-stop-distance=\"25pt\"/><style:text-properties fo:font-size=\"10pt\"/></style:default-style>\
                 <style:style style:name=\"Standard\" style:family=\"paragraph\"><style:paragraph-properties fo:margin-bottom=\"6pt\"/></style:style>\
                 <style:style style:name=\"HF\" style:family=\"paragraph\" style:parent-style-name=\"Standard\"><style:paragraph-properties fo:margin-bottom=\"0pt\"/><style:text-properties fo:font-size=\"7pt\"/></style:style>\
                 <style:style style:name=\"Boxed\" style:family=\"paragraph\" style:parent-style-name=\"Standard\"><style:paragraph-properties fo:margin-left=\"15pt\" fo:margin-right=\"10pt\" fo:background-color=\"#eeeeee\" \
                 fo:border-left=\"2pt solid #ff0000\" fo:padding-left=\"8pt\"><style:tab-stops><style:tab-stop style:position=\"300pt\" style:type=\"right\" style:leader-style=\"dotted\" style:leader-text=\".\"/></style:tab-stops></style:paragraph-properties></style:style>\
                 </office:styles><office:automatic-styles>\
                 <style:style style:name=\"MP1\" style:family=\"paragraph\" style:parent-style-name=\"HF\"><style:paragraph-properties fo:border-bottom=\"0.5pt solid #d9d5cb\" fo:padding-bottom=\"6pt\"><style:tab-stops>\
                 <style:tab-stop style:position=\"481.9pt\" style:type=\"right\"/></style:tab-stops></style:paragraph-properties></style:style>\
                 <style:page-layout style:name=\"L1\"><style:page-layout-properties fo:page-width=\"595.3pt\" fo:page-height=\"841.9pt\" fo:margin-top=\"28pt\" fo:margin-bottom=\"55pt\" fo:margin-left=\"56.7pt\" fo:margin-right=\"56.7pt\"/>\
                 <style:header-style><style:header-footer-properties fo:min-height=\"37pt\" fo:margin-bottom=\"10pt\" style:dynamic-spacing=\"true\"/></style:header-style></style:page-layout></office:automatic-styles>\
                 <office:master-styles><style:master-page style:name=\"Standard\" style:page-layout-name=\"L1\"><style:header>{header}</style:header></style:master-page></office:master-styles></office:document-styles>"
            )
            .into(),
        ),
        (
            "content.xml",
            format!("{head}<office:document-content {NS}><office:automatic-styles>{automatic}</office:automatic-styles><office:body><office:text>{body}</office:text></office:body></office:document-content>").into(),
        ),
    ];
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (n, d) in parts {
        z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(&d).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn part(bytes: &[u8], name: &str) -> String {
    let mut s = String::new();
    zip::ZipArchive::new(Cursor::new(bytes)).unwrap().by_name(name).unwrap().read_to_string(&mut s).unwrap();
    s
}

fn p(style: &str, text: &str) -> String {
    format!("<text:p text:style-name=\"{style}\">{text}</text:p>")
}

fn setting(name: &str, on: bool) -> String {
    format!("<config:config-item config:name=\"{name}\" config:type=\"boolean\">{on}</config:config-item>")
}

fn both(automatic: &str, body: &str, header: &str, settings: &str) -> [Doc; 2] {
    let a = odt::read(&file(automatic, body, header, settings), false).unwrap();
    let b = odt::read(&odt::write(&a), false).unwrap();
    [a, b]
}

fn labels(ps: &[Para]) -> Vec<String> {
    geo::labels(ps, &|_| "*".into())
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.06
}

#[test]
fn a_paragraph_keeps_its_place_lines_and_tab_stops() {
    let auto = "<style:style style:name=\"P1\" style:family=\"paragraph\" style:parent-style-name=\"Boxed\"><style:paragraph-properties fo:margin-left=\"0pt\" fo:text-indent=\"12pt\" fo:line-height=\"15pt\" fo:border=\"none\">\
        <style:tab-stops><style:tab-stop style:position=\"150pt\" style:type=\"center\"/></style:tab-stops></style:paragraph-properties></style:style>\
        <style:style style:name=\"P2\" style:family=\"paragraph\" style:parent-style-name=\"Standard\"><style:paragraph-properties style:line-height-at-least=\"18pt\"/></style:style>";
    let body = p("Boxed", "In a box") + &p("P1", "Own place") + &p("P2", "At least");
    for d in both(auto, &body, "", &setting("TabsRelativeToIndent", false)) {
        let at: Vec<_> = d.paras.iter().map(|p| geo::place(p, &d.looks.of(p))).collect();
        // The border and its space are inside the indent.
        assert_eq!((at[0].left, at[0].right, at[0].shade), (25.0, 10.0, 0xFFEEEEEEu32 as i32));
        assert_eq!((at[0].rules[geo::LEFT].width, at[0].rules[geo::LEFT].space, at[0].rules[geo::LEFT].color), (2.0, 8.0, 0xFFFF0000u32 as i32));
        assert_eq!((at[0].stops[0].at, at[0].stops[0].kind, at[0].stops[0].lead), (300.0, StopKind::Right, Some('.')));
        assert_eq!((at[1].left, at[1].right, at[1].first, at[1].line), (0.0, 10.0, 12.0, Some(LineRule::Exact(15.0))));
        assert_eq!(at[1].rules[geo::LEFT].width, 0.0);
        assert_eq!((at[1].stops[0].at, at[1].stops[0].kind), (150.0, StopKind::Centre));
        assert_eq!((at[2].line, at[2].stops.len()), (Some(LineRule::AtLeast(18.0)), 0));
        assert_eq!(d.looks.tab, 25.0);
    }
}

#[test]
fn a_tab_stop_counts_from_the_indent_where_the_file_says_so() {
    for (relative, at) in [(true, 315.0), (false, 300.0)] {
        for d in both("", &p("Boxed", "Text"), "", &setting("TabsRelativeToIndent", relative)) {
            assert_eq!(geo::place(&d.paras[0], &d.looks.of(&d.paras[0])).stops[0].at, at);
        }
    }
}

#[test]
fn lists_keep_their_numbers_marks_and_indents() {
    let level = |n: u32, what: &str, left: f32, hang: f32| {
        format!(
            "<text:list-level-style-{what} text:level=\"{n}\"><style:list-level-properties text:list-level-position-and-space-mode=\"label-alignment\">\
             <style:list-level-label-alignment text:label-followed-by=\"listtab\" fo:text-indent=\"-{hang}pt\" fo:margin-left=\"{left}pt\"/></style:list-level-properties></text:list-level-style-{}>",
            what.split(' ').next().unwrap()
        )
    };
    let auto = format!(
        "<text:list-style style:name=\"N\">{}{}</text:list-style><text:list-style style:name=\"D\">{}</text:list-style>",
        level(1, "number style:num-format=\"1\" style:num-suffix=\".\"", 20.0, 20.0),
        level(2, "number style:num-format=\"1\" text:display-levels=\"2\"", 35.0, 25.0),
        level(1, "bullet text:bullet-char=\"\u{2013}\"", 14.0, 14.0)
    );
    let item = |inner: String| format!("<text:list-item>{inner}</text:list-item>");
    let list = |style: &str, id: &str, inner: String| format!("<text:list xml:id=\"{id}\" text:style-name=\"{style}\">{inner}</text:list>");
    let body = list("N", "a", item(p("Standard", "One") + &format!("<text:list>{}</text:list>", item(p("Standard", "Under one")))))
        + &p("Standard", "Text between")
        + &list("D", "b", item(p("Standard", "Dash")))
        + &format!("<text:list text:continue-list=\"a\" text:style-name=\"N\">{}</text:list>", item(p("Standard", "Two")));
    for d in both(&auto, &body, "", "") {
        assert_eq!(labels(&d.paras), ["1.", "1.1", "", "\u{2013}", "2."]);
        let at: Vec<_> = d.paras.iter().map(|p| geo::place(p, &d.looks.of(p))).map(|p| (p.left, p.first)).collect();
        assert_eq!(at, [(20.0, -20.0), (35.0, -25.0), (0.0, 0.0), (14.0, -14.0), (20.0, -20.0)]);
    }
}

#[test]
fn a_table_keeps_its_place_space_and_lines() {
    let auto = "<style:style style:name=\"T\" style:family=\"table\"><style:table-properties style:width=\"300pt\" fo:margin-left=\"10pt\" table:align=\"left\"/></style:style>\
        <style:style style:name=\"T.A\" style:family=\"table-column\"><style:table-column-properties style:column-width=\"100pt\"/></style:style>\
        <style:style style:name=\"T.B\" style:family=\"table-column\"><style:table-column-properties style:column-width=\"200pt\"/></style:style>\
        <style:style style:name=\"T.1\" style:family=\"table-row\"><style:table-row-properties style:row-height=\"40pt\" fo:keep-together=\"always\"/></style:style>\
        <style:style style:name=\"T.A1\" style:family=\"table-cell\"><style:table-cell-properties fo:padding-left=\"3pt\" fo:padding-right=\"4pt\" fo:border-left=\"none\" fo:border-right=\"none\" fo:border-top=\"1.5pt solid #15140f\" fo:border-bottom=\"0.5pt solid #d9d5cb\"/></style:style>\
        <style:style style:name=\"T.B1\" style:family=\"table-cell\"><style:table-cell-properties fo:padding-left=\"0pt\" fo:padding-right=\"4pt\" fo:border=\"none\"/></style:style>";
    let body = format!(
        "<table:table table:name=\"T\" table:style-name=\"T\"><table:table-column table:style-name=\"T.A\"/><table:table-column table:style-name=\"T.B\"/><table:table-row table:style-name=\"T.1\">\
         <table:table-cell table:style-name=\"T.A1\" office:value-type=\"string\">{}</table:table-cell><table:table-cell table:style-name=\"T.B1\" office:value-type=\"string\">{}{}</table:table-cell></table:table-row></table:table>{}",
        p("Boxed", "Boxed"),
        p("Standard", "Text"),
        p("Standard", &frame(40, 10)),
        p("Standard", "After")
    );
    for d in both(auto, &body, "", "") {
        let t = d.paras[0].table.as_ref().unwrap();
        let at = t.place.as_deref().unwrap();
        assert!(near(at.width, 300.0), "{}", at.width);
        assert_eq!((at.pads_at(0, 0)[1], at.pads_at(0, 0)[3], at.pads_at(0, 1)[1]), (3.0, 4.0, 0.0));
        assert_eq!((&at.heights, &at.whole), (&vec![(0, 40.0, true)], &vec![0]));
        // A cell has lines of its own only where they are not those of the table.
        let line = |c: u32, k: usize| at.edges.iter().find(|e| e.0 == (0, c)).and_then(|e| e.1[k]).unwrap_or(t.lines[k]).width;
        assert_eq!([line(0, 0), line(0, 1), line(0, 2), line(1, 0), line(1, 2)], [1.5, 0.0, 0.5, 0.0, 0.0]);
        let rich = |c: u32| &t.rich.iter().find(|r| r.0 == (0, c)).unwrap().1;
        assert_eq!(geo::place(&rich(0)[0], &d.looks.of(&rich(0)[0])).rules[geo::LEFT].width, 2.0);
        assert!(rich(1).iter().any(|p| p.image.as_ref().or(p.mark.as_ref()).is_some_and(|i| i.bytes == PNG)));
    }
}

#[test]
fn a_header_keeps_its_logo_tab_stop_line_and_page_field() {
    let header = p("MP1", &(frame(88, 13) + "<text:tab/>VS-NDA page <text:page-number text:select-page=\"current\">1</text:page-number>"));
    for d in both("", &p("Standard", "Text"), &header, "") {
        assert_eq!(d.header.trim(), "VS-NDA page {PAGE}");
        let b = geo::hf_body(&d.hf_bodies, false, 0, 0, &d.header).unwrap();
        assert_eq!(b.paras.len(), 1);
        assert_eq!(b.paras[0].text(), format!("{PIC}\tVS-NDA page {{PAGE}}"));
        let g = b.paras[0].geo.as_deref().unwrap();
        assert_eq!((g.pics.len(), g.pics[0].w, g.pics[0].h), (1, 88.0, 13.0));
        assert_eq!(g.pics[0].pic.bytes, PNG);
        let at = geo::place(&b.paras[0], &d.looks.of(&b.paras[0]));
        assert!(near(at.stops[0].at, 481.9));
        assert_eq!((at.rules[geo::BOTTOM].width, at.rules[geo::BOTTOM].space), (0.5, 6.0));
        assert_eq!(d.looks.of(&b.paras[0]).size_pt, 7.0);
        // The text starts under the whole header area.
        assert!(near(d.looks.page.head_at, 28.0) && near(d.looks.page.top, 65.0), "{} {}", d.looks.page.head_at, d.looks.page.top);
    }
}

#[test]
fn a_save_says_how_libreoffice_places_the_text() {
    let d = odt::read(&file("", &p("Standard", "Text"), "", ""), false).unwrap();
    let s = part(&odt::write(&d), "settings.xml");
    // Letters are placed as on the screen and not for one printer, or lines end elsewhere.
    assert!(s.contains("PrinterIndependentLayout\" config:type=\"string\">high-resolution<"), "{s}");
    assert!(s.contains("TabsRelativeToIndent\" config:type=\"boolean\">false<"), "{s}");
}
