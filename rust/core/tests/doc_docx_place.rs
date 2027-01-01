//! The place of text, lists, tables and headers in a .docx: read as Word shows it, and the same after a save.
use documents_core::doc::geo::{self, LineRule, StopKind, PIC};
use documents_core::doc::{docx, Doc, Para};
use std::io::{Cursor, Read, Write};

const NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
    xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\"";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\nIDATx\x9cc\0\x01\0\0\x05\0\x01\r\n-\xb4\0\0\0\0IEND\xaeB`\x82";

fn inline(w: u32, h: u32) -> String {
    format!(
        "<w:r><w:drawing><wp:inline><wp:extent cx=\"{}\" cy=\"{}\"/><wp:docPr id=\"1\" name=\"logo\"/><a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\">\
         <a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
         <pic:blipFill><a:blip r:embed=\"rIdP\"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>",
        w * 12700,
        h * 12700
    )
}

fn file(body: &str, header: &str, settings: &str) -> Vec<u8> {
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>";
    let rel = |id: &str, kind: &str, to: &str| format!("<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}\" Target=\"{to}\"/>");
    let rels = |s: String| format!("{head}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{s}</Relationships>");
    let level = |l: u32, fmt: &str, text: &str, left: u32, hang: u32| {
        format!("<w:lvl w:ilvl=\"{l}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"{fmt}\"/><w:lvlText w:val=\"{text}\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"{left}\" w:hanging=\"{hang}\"/></w:pPr></w:lvl>")
    };
    let parts: Vec<(&str, Vec<u8>)> = vec![
        ("[Content_Types].xml", format!("{head}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/></Types>").into()),
        ("_rels/.rels", rels(rel("a", "officeDocument", "word/document.xml")).into()),
        ("word/_rels/document.xml.rels", rels([rel("s", "styles", "styles.xml"), rel("n", "numbering", "numbering.xml"), rel("e", "settings", "settings.xml"), rel("h", "header", "header1.xml"), rel("rIdP", "image", "media/p.png")].concat()).into()),
        ("word/_rels/header1.xml.rels", rels(rel("rIdP", "image", "media/p.png")).into()),
        ("word/media/p.png", PNG.to_vec()),
        ("word/settings.xml", format!("{head}<w:settings {NS}>{settings}</w:settings>").into()),
        (
            "word/styles.xml",
            format!(
                "{head}<w:styles {NS}><w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val=\"20\"/></w:rPr></w:rPrDefault></w:docDefaults>\
                 <w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:pPr><w:spacing w:after=\"120\"/></w:pPr></w:style>\
                 <w:style w:type=\"paragraph\" w:styleId=\"HF\"><w:name w:val=\"HF\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:spacing w:after=\"0\"/></w:pPr><w:rPr><w:sz w:val=\"14\"/></w:rPr></w:style>\
                 <w:style w:type=\"paragraph\" w:styleId=\"Boxed\"><w:name w:val=\"Boxed\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:pBdr><w:left w:val=\"single\" w:sz=\"16\" w:space=\"8\" w:color=\"FF0000\"/></w:pBdr>\
                 <w:shd w:val=\"clear\" w:fill=\"EEEEEE\"/><w:tabs><w:tab w:val=\"right\" w:leader=\"dot\" w:pos=\"6000\"/></w:tabs><w:ind w:left=\"300\" w:right=\"200\"/></w:pPr></w:style></w:styles>"
            )
            .into(),
        ),
        (
            "word/numbering.xml",
            format!(
                "{head}<w:numbering {NS}><w:abstractNum w:abstractNumId=\"0\">{}{}</w:abstractNum><w:abstractNum w:abstractNumId=\"1\">{}</w:abstractNum>\
                 <w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num><w:num w:numId=\"2\"><w:abstractNumId w:val=\"1\"/></w:num></w:numbering>",
                level(0, "decimal", "%1.", 400, 400),
                level(1, "decimal", "%1.%2", 700, 500),
                level(0, "bullet", "\u{2013}", 284, 284)
            )
            .into(),
        ),
        ("word/header1.xml", format!("{head}<w:hdr {NS}>{header}</w:hdr>").into()),
        (
            "word/document.xml",
            format!(
                "{head}<w:document {NS}><w:body>{body}<w:sectPr><w:headerReference w:type=\"default\" r:id=\"h\"/><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
                 <w:pgMar w:top=\"1300\" w:right=\"1134\" w:bottom=\"1100\" w:left=\"1134\" w:header=\"560\" w:footer=\"520\"/></w:sectPr></w:body></w:document>"
            )
            .into(),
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

fn p(ppr: &str, text: &str) -> String {
    format!("<w:p><w:pPr>{ppr}</w:pPr><w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r></w:p>")
}

fn num(id: u32, l: u32) -> String {
    format!("<w:numPr><w:ilvl w:val=\"{l}\"/><w:numId w:val=\"{id}\"/></w:numPr>")
}

fn both(body: &str, header: &str, settings: &str) -> [Doc; 2] {
    let a = docx::read(&file(body, header, settings), false, false).unwrap();
    let b = docx::read(&docx::write(&a), false, false).unwrap();
    [a, b]
}

fn labels(ps: &[Para]) -> Vec<String> {
    geo::labels(ps, &|_| "*".into())
}

#[test]
fn a_paragraph_keeps_its_place_lines_and_tab_stops() {
    let body = p("<w:pStyle w:val=\"Boxed\"/>", "In a box")
        + &p("<w:pBdr><w:top w:val=\"double\" w:sz=\"8\" w:space=\"4\" w:color=\"00FF00\"/></w:pBdr><w:tabs><w:tab w:val=\"center\" w:pos=\"3000\"/></w:tabs><w:spacing w:line=\"300\" w:lineRule=\"exact\"/><w:ind w:left=\"0\" w:right=\"400\" w:firstLine=\"200\"/>", "Own place")
        + &p("<w:pStyle w:val=\"Boxed\"/><w:tabs><w:tab w:val=\"clear\" w:pos=\"6000\"/></w:tabs><w:spacing w:line=\"360\" w:lineRule=\"atLeast\"/><w:ind w:left=\"0\"/>", "No stop");
    for d in both(&body, "", "<w:defaultTabStop w:val=\"500\"/><w:compat><w:doNotUseHTMLParagraphAutoSpacing/></w:compat>") {
        let at: Vec<_> = d.paras.iter().map(|p| geo::place(p, &d.looks.of(p))).collect();
        assert_eq!((at[0].left, at[0].right, at[0].shade), (15.0, 10.0, 0xFFEEEEEEu32 as i32));
        assert_eq!((at[0].rules[geo::LEFT].width, at[0].rules[geo::LEFT].space, at[0].rules[geo::LEFT].color), (2.0, 8.0, 0xFFFF0000u32 as i32));
        assert_eq!((at[0].stops[0].at, at[0].stops[0].kind, at[0].stops[0].lead), (300.0, StopKind::Right, Some('.')));
        assert_eq!((at[1].left, at[1].right, at[1].first, at[1].line), (0.0, 20.0, 10.0, Some(LineRule::Exact(15.0))));
        // Two lines of 1 point with a gap of 1 point.
        assert_eq!((at[1].rules[geo::TOP].kind, at[1].rules[geo::TOP].width), (1, 3.0));
        assert_eq!((at[1].stops[0].at, at[1].stops[0].kind), (150.0, StopKind::Centre));
        assert_eq!((at[2].left, at[2].line, at[2].stops.len()), (0.0, Some(LineRule::AtLeast(18.0)), 0));
        assert_eq!((d.looks.tab, d.looks.add_space), (25.0, true));
        assert_eq!((d.looks.page.head_at, d.looks.page.foot_at), (28.0, 26.0));
    }
}

#[test]
fn lists_keep_their_numbers_marks_and_indents() {
    let body = p(&num(1, 0), "One")
        + &p(&num(1, 1), "Under one")
        + &p("", "Text between")
        + &p(&num(1, 1), "Under one again")
        + &p(&num(2, 0), "Dash")
        + &p(&num(1, 0), "Two")
        + &p(&(num(1, 1) + "<w:ind w:left=\"1000\" w:hanging=\"300\"/>"), "Own indent");
    for d in both(&body, "", "") {
        assert_eq!(labels(&d.paras), ["1.", "1.1", "", "1.2", "\u{2013}", "2.", "2.1"]);
        let at: Vec<_> = d.paras.iter().map(|p| geo::place(p, &d.looks.of(p))).map(|p| (p.left, p.first)).collect();
        assert_eq!(at, [(20.0, -20.0), (35.0, -25.0), (0.0, 0.0), (35.0, -25.0), (14.2, -14.2), (20.0, -20.0), (50.0, -15.0)]);
    }
}

#[test]
fn a_table_keeps_its_place_space_and_lines() {
    let cell = |w: u32, pr: &str, inner: &str| format!("<w:tc><w:tcPr><w:tcW w:w=\"{w}\" w:type=\"dxa\"/>{pr}</w:tcPr>{inner}</w:tc>");
    let line = "<w:tcBorders><w:top w:val=\"single\" w:sz=\"12\" w:color=\"15140F\"/><w:left w:val=\"nil\"/><w:bottom w:val=\"single\" w:sz=\"4\" w:color=\"D9D5CB\"/><w:right w:val=\"nil\"/></w:tcBorders>";
    let body = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"6000\" w:type=\"dxa\"/><w:tblInd w:w=\"200\" w:type=\"dxa\"/><w:tblCellMar><w:left w:w=\"60\" w:type=\"dxa\"/><w:right w:w=\"80\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr>\
         <w:tblGrid><w:gridCol w:w=\"2000\"/><w:gridCol w:w=\"4000\"/></w:tblGrid><w:tr><w:trPr><w:cantSplit/><w:trHeight w:val=\"800\" w:hRule=\"exact\"/></w:trPr>{}{}</w:tr></w:tbl>{}",
        cell(2000, line, &p("<w:pStyle w:val=\"Boxed\"/>", "Boxed")),
        cell(4000, "<w:tcMar><w:left w:w=\"0\" w:type=\"dxa\"/></w:tcMar>", &(p("", "Text") + &format!("<w:p>{}</w:p>", inline(40, 10)))),
        p("", "After")
    );
    let [a, b] = both(&body, "", "");
    for d in [&a, &b] {
        let t = d.paras[0].table.as_ref().unwrap();
        let at = t.place.as_deref().unwrap();
        assert_eq!((at.width, at.pads[1], at.pads[3]), (300.0, 3.0, 4.0));
        assert_eq!((at.pads_at(0, 1)[1], at.pads_at(0, 0)[1]), (0.0, 3.0));
        assert_eq!((&at.heights, &at.whole), (&vec![(0, 40.0, true)], &vec![0]));
        let e = &at.edges.iter().find(|e| e.0 == (0, 0)).unwrap().1;
        assert_eq!((e[0].as_ref().unwrap().width, e[2].as_ref().unwrap().width), (1.5, 0.5));
        assert!(e[1].as_ref().is_none_or(|e| e.width == 0.0));
        // The style of the text in a cell, and a picture in a cell.
        let rich = |c: u32| &t.rich.iter().find(|r| r.0 == (0, c)).unwrap().1;
        assert_eq!(rich(0)[0].style_id.as_deref(), Some("Boxed"));
        assert!(rich(1).iter().any(|p| p.image.as_ref().or(p.mark.as_ref()).is_some_and(|i| i.bytes == PNG)));
    }
    assert_eq!(a.paras[0].table.as_ref().unwrap().place, b.paras[0].table.as_ref().unwrap().place);
}

#[test]
fn a_header_keeps_its_logo_tab_stop_line_and_page_field() {
    let header = format!(
        "<w:p><w:pPr><w:pStyle w:val=\"HF\"/><w:pBdr><w:bottom w:val=\"single\" w:sz=\"4\" w:space=\"6\" w:color=\"D9D5CB\"/></w:pBdr><w:tabs><w:tab w:val=\"right\" w:pos=\"9638\"/></w:tabs></w:pPr>{}\
         <w:r><w:tab/><w:t xml:space=\"preserve\">VS-NDA page </w:t></w:r><w:fldSimple w:instr=\" PAGE \"><w:r><w:t>1</w:t></w:r></w:fldSimple></w:p>",
        inline(88, 13)
    );
    for d in both(&p("", "Text"), &header, "") {
        assert_eq!(d.header, "\tVS-NDA page {PAGE}");
        let b = geo::hf_body(&d.hf_bodies, false, 0, 0, &d.header).unwrap();
        assert_eq!(b.paras.len(), 1);
        assert_eq!(b.paras[0].text(), format!("{PIC}\tVS-NDA page {{PAGE}}"));
        let g = b.paras[0].geo.as_deref().unwrap();
        let logo = b.paras[0].runs[0].art.as_ref().unwrap();
        assert_eq!((logo.w, logo.h, g.stops[0].at), (88.0, 13.0, 481.9));
        assert_eq!(logo.art.picture().unwrap().bytes, PNG);
        let at = geo::place(&b.paras[0], &d.looks.of(&b.paras[0]));
        assert_eq!((at.rules[geo::BOTTOM].width, at.rules[geo::BOTTOM].space), (0.5, 6.0));
        assert_eq!(d.looks.of(&b.paras[0]).size_pt, 7.0);
    }
    // Another text in the header: the plain header is written, and not the old one.
    let mut d = docx::read(&file(&p("", "Text"), &header, ""), false, false).unwrap();
    d.header = "New".into();
    let x = part(&docx::write(&d), "word/header1.xml");
    assert!(x.contains("New") && !x.contains("VS-NDA"), "{x}");
}
