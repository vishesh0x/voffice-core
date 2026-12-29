//! What a table style of Word gives to its cells: the parts of the table, wide bands, corners, text and paragraphs.
use documents_core::doc::{Doc, Para, Table};
use documents_core::file::word;
use std::io::Write;

const W: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";

fn docx(styles: &str, body: &str, settings: &str) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let ct = "application/vnd.openxmlformats-officedocument.wordprocessingml";
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let rels = |x: &str| format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{x}</Relationships>");
    for (name, text) in [
        ("[Content_Types].xml", format!("<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"{ct}.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"{ct}.styles+xml\"/><Override PartName=\"/word/settings.xml\" ContentType=\"{ct}.settings+xml\"/></Types>")),
        ("_rels/.rels", rels(&format!("<Relationship Id=\"r1\" Type=\"{rel}/officeDocument\" Target=\"word/document.xml\"/>"))),
        ("word/_rels/document.xml.rels", rels(&format!("<Relationship Id=\"r1\" Type=\"{rel}/styles\" Target=\"styles.xml\"/><Relationship Id=\"r2\" Type=\"{rel}/settings\" Target=\"settings.xml\"/>"))),
        ("word/styles.xml", format!("<w:styles {W}><w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val=\"20\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"160\"/></w:pPr></w:pPrDefault></w:docDefaults>{styles}</w:styles>")),
        ("word/settings.xml", format!("<w:settings {W}>{settings}</w:settings>")),
        ("word/document.xml", format!("<w:document {W}><w:body>{body}</w:body></w:document>")),
    ] {
        z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(text.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn part(kind: &str, x: &str) -> String {
    format!("<w:tblStylePr w:type=\"{kind}\">{x}</w:tblStylePr>")
}

fn fill(c: &str) -> String {
    format!("<w:tcPr><w:shd w:val=\"clear\" w:fill=\"{c}\"/></w:tcPr>")
}

const NORMAL: &str = "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"N\"><w:name w:val=\"Normal\"/></w:style>";

fn style() -> String {
    let line = |n: &str, c: &str| format!("<w:{n} w:val=\"single\" w:sz=\"8\" w:color=\"{c}\"/>");
    let head = format!("<w:pPr><w:spacing w:before=\"120\"/><w:jc w:val=\"center\"/></w:pPr><w:rPr><w:b/><w:caps/><w:color w:val=\"FFFFFF\"/><w:sz w:val=\"28\"/></w:rPr><w:tcPr><w:tcBorders>{}{}</w:tcBorders><w:shd w:val=\"clear\" w:fill=\"111111\"/><w:tcMar><w:top w:w=\"60\" w:type=\"dxa\"/></w:tcMar><w:vAlign w:val=\"bottom\"/></w:tcPr>", line("bottom", "AA0000"), line("insideH", "00AA00"));
    format!(
        "{NORMAL}<w:style w:type=\"paragraph\" w:styleId=\"Red\"><w:name w:val=\"Red\"/><w:pPr><w:jc w:val=\"right\"/></w:pPr><w:rPr><w:color w:val=\"FF0000\"/><w:sz w:val=\"40\"/></w:rPr></w:style><w:style w:type=\"table\" w:styleId=\"T\"><w:name w:val=\"T\"/><w:pPr><w:spacing w:after=\"0\"/></w:pPr><w:tblPr><w:tblStyleRowBandSize w:val=\"2\"/></w:tblPr>{}{}{}{}{}{}{}</w:style>",
        part("firstRow", &head),
        part("lastRow", "<w:rPr><w:u w:val=\"single\"/></w:rPr>"),
        part("firstCol", "<w:rPr><w:i/></w:rPr>"),
        part("band1Horz", &format!("<w:tcPr><w:tcBorders>{}</w:tcBorders><w:shd w:val=\"clear\" w:fill=\"222222\"/></w:tcPr>", line("top", "0000AA"))),
        part("band2Horz", &fill("333333")),
        part("nwCell", &fill("444444")),
        part("seCell", &fill("555555")),
    )
}

/// A table of the style T with one letter in each cell; `cell` and `row` give more for a cell and a row.
fn table(rows: usize, cols: usize, look: &str, row: &dyn Fn(usize) -> &'static str, text: &dyn Fn(usize, usize) -> &'static str) -> String {
    let mut x = format!("<w:tbl><w:tblPr><w:tblStyle w:val=\"T\"/><w:tblLook w:val=\"{look}\"/></w:tblPr><w:tblGrid>{}</w:tblGrid>", "<w:gridCol w:w=\"1000\"/>".repeat(cols));
    for r in 0..rows {
        x += &format!("<w:tr>{}", row(r));
        for c in 0..cols {
            x += &format!("<w:tc>{}</w:tc>", text(r, c));
        }
        x += "</w:tr>";
    }
    x + "</w:tbl><w:p/>"
}

const A: &str = "<w:p><w:r><w:t>a</w:t></w:r></w:p>";

fn first(d: &Doc) -> &Table {
    d.paras.iter().find_map(|p| p.table.as_ref()).unwrap()
}

fn cell(t: &Table, r: u32, c: u32) -> &Para {
    &t.rich.iter().find(|(k, _)| *k == (r, c)).unwrap().1[0]
}

fn shade(t: &Table, r: u32, c: u32) -> i32 {
    t.shading.iter().find(|(k, _)| *k == (r, c)).map_or(0, |(_, v)| v & 0xFFFFFF)
}

#[test]
fn parts_bands_and_corners() {
    let b = docx(&style(), &table(6, 3, "0460", &|_| "", &|r, c| match (r, c) {
        (0, 1) => "<w:p><w:pPr><w:pStyle w:val=\"Red\"/></w:pPr><w:r><w:t>a</w:t></w:r></w:p>",
        (0, 2) => "<w:p><w:pPr><w:jc w:val=\"left\"/></w:pPr><w:r><w:rPr><w:b w:val=\"0\"/><w:caps w:val=\"0\"/></w:rPr><w:t>a</w:t></w:r></w:p>",
        (1, 0) => "<w:p/>",
        _ => A,
    }), "");
    let d = word::read(&b, "docx").unwrap();
    let t = first(&d);
    let fills: Vec<i32> = (0..6).map(|r| shade(t, r, 1)).collect();
    assert_eq!(fills, [0x111111, 0x222222, 0x222222, 0x333333, 0x333333, 0x222222]);
    // Without the first column there is no corner.
    assert_eq!((shade(t, 0, 0), shade(t, 5, 2)), (0x111111, 0x222222));
    let (p, r) = (cell(t, 0, 0), &cell(t, 0, 0).runs[0]);
    assert_eq!((p.align, p.before, p.after), (1, Some(6.0), Some(0.0)));
    assert_eq!((r.b, r.caps, r.color, r.size), (true, true, -1, 14.0));
    // The style of the paragraph and the text itself are stronger.
    let (p, r) = (cell(t, 0, 1), &cell(t, 0, 1).runs[0]);
    assert_eq!((p.align, r.b, r.color, r.size), (2, true, 0, 0.0));
    let (p, r) = (cell(t, 0, 2), &cell(t, 0, 2).runs[0]);
    assert_eq!((p.align, r.b, r.caps), (0, false, false));
    assert!(cell(t, 5, 0).runs[0].u && !cell(t, 4, 0).runs[0].u);
    assert_eq!(t.v_align, [((0, 0), 2), ((0, 1), 2), ((0, 2), 2)]);
    let pl = t.place.as_ref().unwrap();
    assert_eq!((pl.pads_at(0, 0)[0], pl.pads_at(1, 0)[0]), (3.0, 0.0));
    // The line of a band is over its first row only, and the line of the header is under it.
    let top = |r: u32| pl.edges.iter().find(|(k, _)| *k == (r, 1)).and_then(|(_, e)| e[0]).map(|e| e.color & 0xFFFFFF);
    assert_eq!([1, 2, 3, 5].map(top), [Some(0x0000AA), None, None, Some(0x0000AA)]);
    assert_eq!(pl.edges[0].1[2].map(|e| e.color & 0xFFFFFF), Some(0xAA0000));
}

#[test]
fn header_rows_and_corners() {
    let head = |r: usize| if r < 2 { "<w:trPr><w:tblHeader/></w:trPr>" } else { "" };
    let d = word::read(&docx(&style(), &table(5, 2, "01E0", &head, &|_, _| A), ""), "docx").unwrap();
    let t = first(&d);
    let fills: Vec<i32> = (0..5).map(|r| shade(t, r, 0)).collect();
    assert_eq!(fills, [0x444444, 0x444444, 0x222222, 0x222222, 0x333333]);
    assert_eq!((shade(t, 1, 1), shade(t, 4, 1)), (0x111111, 0x555555));
    assert!(cell(t, 3, 0).runs[0].i && !cell(t, 3, 1).runs[0].i);
    let line = |r: u32| t.place.as_ref().unwrap().edges.iter().find(|(k, _)| *k == (r, 1)).and_then(|(_, e)| e[2]).map(|e| e.color & 0xFFFFFF);
    assert_eq!([line(0), line(1)], [Some(0x00AA00), Some(0xAA0000)]);
}

#[test]
fn size_of_the_standard_style() {
    // Word: 11 and 12 points of the standard style are weaker than the size of a table style, unless the file says no.
    let styles = style().replacen("<w:name w:val=\"Normal\"/>", "<w:name w:val=\"Normal\"/><w:rPr><w:sz w:val=\"24\"/></w:rPr>", 1);
    let body = table(2, 1, "0020", &|_| "", &|r, _| if r == 0 { A } else { "<w:p/>" });
    let size = |settings: &str| cell(first(&word::read(&docx(&styles, &body, settings), "docx").unwrap()), 0, 0).runs[0].size;
    assert_eq!(size(""), 14.0);
    let no = "<w:compat><w:compatSetting w:name=\"overrideTableStyleFontSizeAndJustification\" w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"1\"/></w:compat>";
    assert_eq!(size(no), 0.0);
}

#[test]
fn one_side_without_a_line_keeps_the_table_lines() {
    let line = |n: &str| format!("<w:{n} w:val=\"single\" w:sz=\"4\" w:color=\"123456\"/>");
    let b = format!("<w:tbl><w:tblPr><w:tblBorders>{}{}{}{}</w:tblBorders></w:tblPr><w:tblGrid><w:gridCol w:w=\"900\"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcBorders><w:top w:val=\"nil\"/></w:tcBorders></w:tcPr>{A}</w:tc></w:tr></w:tbl><w:p/>", line("top"), line("left"), line("bottom"), line("right"));
    let d = word::read(&docx(NORMAL, &b, ""), "docx").unwrap();
    let t = first(&d);
    assert_eq!((t.borders, t.lines[1].color & 0xFFFFFF, t.place.as_ref().unwrap().edges[0].1[0].map(|e| e.width)), (true, 0x123456, Some(0.0)));
}
