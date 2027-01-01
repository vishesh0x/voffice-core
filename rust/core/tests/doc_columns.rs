//! Columns of text with widths of their own, more than four of them, and the line between them, in each format.
use documents_core::doc::{docx, odt, rtf, Doc, PageSetup};
use std::io::{Cursor, Read, Write};

const NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";

/// A Word file on a page with 500 points of text.
fn file(cols: &str) -> Vec<u8> {
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>";
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (n, d) in [
        ("[Content_Types].xml", format!("{head}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/></Types>")),
        ("_rels/.rels", format!("{head}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"a\" Type=\"{rel}\" Target=\"word/document.xml\"/></Relationships>")),
        ("word/document.xml", format!("{head}<w:document {NS}><w:body><w:p><w:r><w:t>One</w:t></w:r></w:p><w:sectPr><w:pgSz w:w=\"12000\" w:h=\"16000\"/><w:pgMar w:left=\"1000\" w:right=\"1000\" w:top=\"1000\" w:bottom=\"1000\"/><w:pgNumType w:start=\"3\"/>{cols}</w:sectPr></w:body></w:document>")),
    ] {
        z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(d.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn read(cols: &str) -> Doc {
    docx::read(&file(cols), false, false).unwrap()
}

fn cols_xml(d: &Doc) -> String {
    let mut z = zip::ZipArchive::new(Cursor::new(docx::write(d))).unwrap();
    let mut s = String::new();
    z.by_name("word/document.xml").unwrap().read_to_string(&mut s).unwrap();
    let s = &s[s.rfind("<w:sectPr").unwrap()..];
    s.find("<w:cols").map_or(String::new(), |k| s[k..].split("</w:sectPr>").next().unwrap().to_string())
}

/// Each column with the gap after it, in whole points.
fn whole(p: &PageSetup) -> Vec<(i32, i32)> {
    p.columns().iter().map(|c| (c[0].round() as i32, c[1].round() as i32)).collect()
}

const OWN: &str = "<w:cols w:num=\"3\" w:sep=\"1\" w:space=\"400\" w:equalWidth=\"0\"><w:col w:w=\"2000\" w:space=\"400\"/><w:col w:w=\"4000\" w:space=\"600\"/><w:col w:w=\"3000\"/></w:cols>";

#[test]
fn columns_have_the_widths_of_the_file_in_each_format() {
    let mut d = read(OWN);
    let want = [(100, 20), (200, 30), (150, 0)];
    for what in ["docx", "odt", "rtf", "docx again"] {
        assert_eq!((whole(&d.looks.page).as_slice(), d.looks.page.cols, d.looks.page.column_line()), (&want[..], 3, true), "{what}");
        d = match what {
            "docx" => docx::read(&docx::write(&d), false, false).unwrap(),
            "odt" => odt::read(&odt::write(&d), false).unwrap(),
            _ => rtf::read(&rtf::write(&d)).unwrap(),
        };
    }
    assert_eq!(whole(&read(&cols_xml(&d)).looks.page), want);
}

#[test]
fn equal_columns_and_more_than_four_of_them() {
    let d = read("<w:cols w:num=\"2\" w:space=\"400\"/>");
    assert_eq!((whole(&d.looks.page), d.looks.page.column_line()), (vec![(240, 20), (240, 0)], false));
    assert_eq!(cols_xml(&d), "<w:cols w:num=\"2\" w:space=\"400\"/>");
    let d = read("<w:cols w:num=\"5\" w:space=\"200\"/>");
    for d in [docx::read(&docx::write(&d), false, false).unwrap(), odt::read(&odt::write(&d), false).unwrap(), rtf::read(&rtf::write(&d)).unwrap(), d] {
        assert_eq!(whole(&d.looks.page), [(92, 10), (92, 10), (92, 10), (92, 10), (92, 0)]);
    }
    // Widths that the file gives but does not use.
    let d = read(&OWN.replace("equalWidth=\"0\"", "equalWidth=\"1\""));
    assert_eq!((whole(&d.looks.page), d.looks.page.column_line()), (vec![(153, 20), (153, 20), (153, 0)], true));
    // One column is as wide as the text.
    for one in ["", "<w:cols w:space=\"400\"/>", "<w:cols w:space=\"400\" w:equalWidth=\"0\"><w:col w:w=\"3000\"/></w:cols>"] {
        assert_eq!(whole(&read(one).looks.page), [(500, 0)]);
    }
}

#[test]
fn columns_that_the_user_sets_replace_those_of_the_file() {
    let mut d = read(OWN);
    d.looks.page.cols = 2;
    d.looks.page.col_gap = 10.0;
    assert_eq!((whole(&d.looks.page), d.looks.page.column_line()), (vec![(245, 10), (245, 0)], false));
    assert_eq!(cols_xml(&d), "<w:cols w:num=\"2\" w:space=\"200\"/>");
    assert_eq!(whole(&odt::read(&odt::write(&d), false).unwrap().looks.page), [(245, 10), (245, 0)]);
}

#[test]
fn a_text_file_gives_shares_and_room_at_the_sides() {
    let src = |cols: &str| format!(
        "<office:document office:mimetype=\"application/vnd.oasis.opendocument.text\"><office:automatic-styles><style:page-layout style:name=\"p\"><style:page-layout-properties fo:page-width=\"600pt\" fo:page-height=\"800pt\" fo:margin=\"50pt\">{cols}</style:page-layout-properties></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name=\"Standard\" style:page-layout-name=\"p\"/></office:master-styles><office:body><office:text><text:p>One</text:p></office:text></office:body></office:document>"
    );
    let d = odt::read(src("<style:columns fo:column-count=\"2\"><style:column-sep style:width=\"0.5pt\" style:color=\"#000000\" style:height=\"100%\"/><style:column style:rel-width=\"200*\" fo:start-indent=\"0pt\" fo:end-indent=\"10pt\"/><style:column style:rel-width=\"300*\" fo:start-indent=\"10pt\" fo:end-indent=\"0pt\"/></style:columns>").as_bytes(), false).unwrap();
    assert_eq!((whole(&d.looks.page), d.looks.page.column_line()), (vec![(190, 20), (290, 0)], true));
    // All of one width, as LibreOffice writes them.
    let d = odt::read(src("<style:columns fo:column-count=\"2\" fo:column-gap=\"20pt\"><style:column style:rel-width=\"32767*\" fo:start-indent=\"0pt\" fo:end-indent=\"10pt\"/><style:column style:rel-width=\"32768*\" fo:start-indent=\"10pt\" fo:end-indent=\"0pt\"/></style:columns>").as_bytes(), false).unwrap();
    assert_eq!((whole(&d.looks.page), d.looks.page.column_line()), (vec![(240, 20), (240, 0)], false));
}

#[test]
fn rich_text_files_give_columns() {
    let d = rtf::read(br"{\rtf1\ansi\paperw12000\paperh16000\margl1000\margr1000\sectd\cols2\colsx400\linebetcol\colno1\colw2000\colsr400\colno2\colw7600 One\par}").unwrap();
    assert_eq!((whole(&d.looks.page), d.looks.page.column_line()), (vec![(100, 20), (380, 0)], true));
}

#[test]
fn damaged_columns_do_no_harm() {
    for (cols, n) in [
        ("<w:cols w:num=\"0\"/>", 1),
        ("<w:cols w:num=\"-3\" w:equalWidth=\"0\"><w:col w:w=\"-5\"/></w:cols>", 1),
        ("<w:cols w:num=\"100000\" w:space=\"99999999\"/>", 45),
        ("<w:cols w:num=\"2\" w:equalWidth=\"0\"><w:col w:w=\"-2000\" w:space=\"-9\"/><w:col w:w=\"1e30\" w:space=\"NaN\"/></w:cols>", 2),
        ("<w:cols w:num=\"3\" w:equalWidth=\"0\"><w:col w:w=\"2000\"/></w:cols>", 3),
    ] {
        let d = read(cols);
        for d in [docx::read(&docx::write(&d), false, false).unwrap(), odt::read(&odt::write(&d), false).unwrap(), rtf::read(&rtf::write(&d)).unwrap(), d] {
            let c = d.looks.page.columns();
            assert_eq!(c.len(), n, "{cols}");
            assert!(c.iter().all(|c| c[0].is_finite() && c[0] >= 1.0 && c[0] <= 4320.0 && (0.0..=4320.0).contains(&c[1])), "{cols} {c:?}");
        }
    }
}
