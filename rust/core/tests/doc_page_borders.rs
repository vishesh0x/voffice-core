//! The lines around a page: where they stand, on which pages, and that a save keeps them in each format.
use documents_core::doc::geo::Rule;
use documents_core::doc::{docx, odt, rtf, Doc, PageBorders, PageSetup};
use std::io::{Cursor, Read, Write};

const NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";

/// A Word file on a page of 600 by 800 points with margins of 50, 60, 70 and 80 points (left, top, right, bottom).
fn file(borders: &str) -> Vec<u8> {
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>";
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (n, d) in [
        ("[Content_Types].xml", format!("{head}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/></Types>")),
        ("_rels/.rels", format!("{head}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"a\" Type=\"{rel}\" Target=\"word/document.xml\"/></Relationships>")),
        ("word/document.xml", format!("{head}<w:document {NS}><w:body><w:p><w:r><w:t>One</w:t></w:r></w:p><w:sectPr><w:pgSz w:w=\"12000\" w:h=\"16000\"/><w:pgMar w:left=\"1000\" w:right=\"1400\" w:top=\"1200\" w:bottom=\"1600\"/>{borders}</w:sectPr></w:body></w:document>")),
    ] {
        z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(d.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn read(borders: &str) -> Doc {
    docx::read(&file(borders), false, false).unwrap()
}

fn border_xml(d: &Doc) -> String {
    let mut z = zip::ZipArchive::new(Cursor::new(docx::write(d))).unwrap();
    let mut s = String::new();
    z.by_name("word/document.xml").unwrap().read_to_string(&mut s).unwrap();
    s.find("<w:pgBorders").map_or(String::new(), |k| s[k..].split("</w:pgBorders>").next().unwrap().to_string() + "</w:pgBorders>")
}

fn all(val: &str, sz: u32, space: u32) -> String {
    ["top", "left", "bottom", "right"].map(|s| format!("<w:{s} w:val=\"{val}\" w:sz=\"{sz}\" w:space=\"{space}\" w:color=\"FF0000\"/>")).concat()
}

fn of(p: &PageSetup) -> &PageBorders {
    p.borders.as_deref().expect("lines around the page")
}

/// The corners of the lines in whole points: left, top, right, bottom.
fn corners(p: &PageSetup) -> [i32; 4] {
    p.border_box().unwrap().map(|v| v.round() as i32)
}

#[test]
fn lines_stand_at_the_paper_or_at_the_text() {
    let d = read(&format!("<w:pgBorders w:offsetFrom=\"page\">{}</w:pgBorders>", all("single", 8, 24)));
    let b = of(&d.looks.page);
    assert_eq!(b.sides[0], Rule { width: 1.0, color: 0xFFFF_0000_u32 as i32, space: 24.0, kind: 0 });
    assert_eq!((b.of_sheet, b.pages, b.behind), (true, 0, false));
    assert_eq!(corners(&d.looks.page), [24, 24, 576, 776]);
    let d = read(&format!("<w:pgBorders w:display=\"firstPage\" w:zOrder=\"back\">{}</w:pgBorders>", all("single", 16, 4)));
    let b = of(&d.looks.page);
    assert_eq!((b.of_sheet, b.pages, b.behind), (false, 1, true));
    // The line of 2 points stands 4 points outside the text.
    assert_eq!(corners(&d.looks.page), [44, 54, 536, 726]);
    // A side with no line: the others end at the text.
    let d = read("<w:pgBorders w:offsetFrom=\"page\" w:display=\"notFirstPage\"><w:left w:val=\"nil\"/><w:bottom w:val=\"double\" w:sz=\"4\" w:space=\"24\" w:color=\"auto\"/></w:pgBorders>");
    let b = of(&d.looks.page);
    assert_eq!((b.pages, b.sides.map(|s| s.width > 0.0), b.sides[2].kind, b.sides[2].width), (2, [false, false, true, false], 1, 1.5));
    assert_eq!(corners(&d.looks.page), [50, 60, 530, 776]);
    for none in ["", "<w:pgBorders/>", "<w:pgBorders><w:top w:val=\"none\"/></w:pgBorders>"] {
        assert!(read(none).looks.page.borders.is_none());
    }
}

#[test]
fn a_word_file_keeps_what_the_app_does_not_know() {
    let xml = "<w:pgBorders w:offsetFrom=\"page\"><w:top w:val=\"apples\" w:sz=\"20\" w:space=\"24\" w:color=\"auto\" w:shadow=\"1\"/></w:pgBorders>";
    let mut d = read(xml);
    for _ in 0..2 {
        assert_eq!(border_xml(&d), xml);
        assert!(of(&d.looks.page).sides[0].width > 0.0);
        d = docx::read(&docx::write(&d), false, false).unwrap();
    }
}

#[test]
fn each_format_keeps_the_lines_and_the_place_of_the_text() {
    for from in ["page", "text"] {
        let d = read(&format!("<w:pgBorders w:offsetFrom=\"{from}\">{}</w:pgBorders>", all("double", 8, 10)));
        let want = (corners(&d.looks.page), of(&d.looks.page).sides[1].kind, of(&d.looks.page).sides[1].color);
        let margins = |p: &PageSetup| [p.left, p.top, p.right, p.bottom].map(|v| v.round() as i32);
        let odt = odt::read(&odt::write(&d), false).unwrap();
        let rtf = rtf::read(&rtf::write(&d)).unwrap();
        for (what, d) in [("odt", &odt), ("rtf", &rtf), ("odt as docx", &docx::read(&docx::write(&odt), false, false).unwrap()), ("rtf as docx", &docx::read(&docx::write(&rtf), false, false).unwrap())] {
            let p = &d.looks.page;
            assert_eq!((corners(p), of(p).sides[1].kind, of(p).sides[1].color), want, "{what}, from the {from}");
            assert_eq!(margins(p), [50, 60, 70, 80], "{what}, from the {from}");
        }
    }
}

#[test]
fn a_text_file_has_its_text_inside_the_lines() {
    let d = odt::read("<office:document office:mimetype=\"application/vnd.oasis.opendocument.text\"><office:automatic-styles><style:page-layout style:name=\"p\"><style:page-layout-properties fo:page-width=\"600pt\" fo:page-height=\"800pt\" fo:margin=\"30pt\" fo:border=\"2pt solid #0000ff\" fo:padding=\"8pt\"/></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name=\"Standard\" style:page-layout-name=\"p\"/></office:master-styles><office:body><office:text><text:p>One</text:p></office:text></office:body></office:document>".as_bytes(), false).unwrap();
    let p = &d.looks.page;
    assert_eq!([p.left, p.top, p.right, p.bottom], [40.0; 4]);
    assert_eq!((corners(p), of(p).of_sheet), ([30, 30, 570, 770], false));
}

#[test]
fn rich_text_files_give_lines_around_the_page() {
    let d = rtf::read(br"{\rtf1\ansi{\colortbl;\red255\green0\blue0;}\paperw12000\paperh16000\margl1000\margr1000\margt1000\margb1000\sectd\pgbrdropt32\pgbrdrt\brdrs\brdrw20\brsp480\brdrcf1\pgbrdrb\brdrs\brdrw20\brsp480\brdrcf1 One\par}").unwrap();
    let p = &d.looks.page;
    assert_eq!((of(p).of_sheet, of(p).sides[0].color, corners(p)), (true, 0xFFFF_0000_u32 as i32, [50, 24, 550, 776]));
}

#[test]
fn damaged_lines_do_no_harm() {
    for (sz, space) in [("-5", "-9"), ("99999999", "99999999"), ("x", "NaN"), ("1e30", "1e30")] {
        let sides = ["top", "left", "bottom", "right"].map(|s| format!("<w:{s} w:val=\"single\" w:sz=\"{sz}\" w:space=\"{space}\"/>")).concat();
        for from in ["page", "text"] {
            let d = read(&format!("<w:pgBorders w:offsetFrom=\"{from}\">{sides}</w:pgBorders>"));
            for d in [odt::read(&odt::write(&d), false).unwrap(), rtf::read(&rtf::write(&d)).unwrap(), d] {
                if let Some(b) = d.looks.page.border_box() {
                    assert!(b.iter().all(|v| (0.0..=4320.0).contains(v)) && b[0] <= b[2] && b[1] <= b[3], "{b:?}");
                }
            }
        }
    }
}
