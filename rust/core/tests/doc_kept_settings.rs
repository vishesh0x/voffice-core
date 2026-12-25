//! Settings of Word files that the app does not show, rows that start later, and headers of each section: they stay at a save.

use documents_core::doc::{docx, hf, odt, rtf, Doc};
use documents_core::edit::word::WordEdit;
use documents_core::edit::{Addr, Pos};
use std::io::{Cursor, Read, Write};

const NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"";

fn read(body: &str, heads: &[(&str, &str)]) -> Doc {
    let rels: String = heads.iter().map(|(n, _)| format!("<Relationship Id=\"{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/header\" Target=\"{n}.xml\"/>")).collect();
    let mut parts = vec![
        ("[Content_Types].xml".to_string(), "<Types/>".to_string()),
        ("word/document.xml".into(), format!("<w:document {NS}><w:body>{body}</w:body></w:document>")),
        ("word/_rels/document.xml.rels".into(), format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rels}</Relationships>")),
        ("word/settings.xml".into(), format!("<w:settings {NS}><w:evenAndOddHeaders/></w:settings>")),
    ];
    parts.extend(heads.iter().map(|(n, t)| (format!("word/{n}.xml"), format!("<w:hdr {NS}><w:p><w:r><w:t>{t}</w:t></w:r></w:p></w:hdr>"))));
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in parts {
        z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(text.as_bytes()).unwrap();
    }
    docx::read(&z.finish().unwrap().into_inner(), false, true).unwrap()
}

fn body(d: &Doc) -> String {
    let mut out = String::new();
    zip::ZipArchive::new(Cursor::new(docx::write(d))).unwrap().by_name("word/document.xml").unwrap().read_to_string(&mut out).unwrap();
    out
}

fn p(pr: &str, t: &str) -> String {
    format!("<w:p><w:pPr>{pr}</w:pPr><w:r><w:t>{t}</w:t></w:r></w:p>")
}

#[test]
fn settings_of_paragraphs_and_sections_stay_in_their_order() {
    let frame = "<w:framePr w:w=\"3000\" w:hSpace=\"141\" w:wrap=\"around\" w:vAnchor=\"text\" w:hAnchor=\"page\" w:x=\"900\" w:y=\"30\"/>";
    let d = read(
        &format!(
            "{}<w:sectPr><w:type w:val=\"continuous\"/><w:pgSz w:w=\"12240\" w:h=\"15840\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\"/>\
             <w:pgBorders><w:top w:val=\"single\" w:sz=\"4\" w:space=\"1\" w:color=\"auto\"/></w:pgBorders><w:pgNumType w:start=\"5\"/><w:cols w:num=\"2\" w:equalWidth=\"0\"><w:col w:w=\"3000\" w:space=\"300\"/><w:col w:w=\"6060\"/></w:cols></w:sectPr>",
            p(&format!("<w:keepNext/>{frame}<w:kinsoku w:val=\"0\"/><w:bidi/><w:jc w:val=\"center\"/><w:outlineLvl w:val=\"2\"/>"), "x")
        ),
        &[],
    );
    let x = body(&d);
    let at = |s: &str| x.find(s).unwrap_or_else(|| panic!("no {s} in {x}"));
    assert!(at("<w:keepNext") < at("<w:framePr") && at("<w:framePr") < at("<w:kinsoku") && at("<w:bidi/>") < at("<w:jc ") && at("<w:jc ") < at("<w:outlineLvl"));
    assert!(at("<w:type w:val=\"continuous\"/>") < at("<w:pgSz") && at("<w:pgMar") < at("<w:pgBorders>") && at("<w:pgBorders>") < at("<w:pgNumType") && at("<w:pgNumType") < at("<w:col w:w=\"3000\""));
    // Other columns: those of the file go.
    let mut e = d.clone();
    e.looks.page.cols = 3;
    let x = body(&e);
    assert!(x.contains("<w:cols w:num=\"3\"") && !x.contains("<w:col ") && x.contains("<w:pgBorders>"));
}

#[test]
fn a_section_that_is_cut_starts_a_page_and_goes_on_with_the_numbers() {
    let d = read(&format!("{}{}<w:sectPr><w:type w:val=\"continuous\"/><w:pgNumType w:start=\"5\"/><w:vAlign w:val=\"center\"/></w:sectPr>", p("", "a"), p("", "b")), &[]);
    let mut e = WordEdit::new(d);
    e.select(Pos::new(Addr::body(0), 1), Pos::new(Addr::body(0), 1));
    e.end_section();
    let x = body(&e.doc);
    assert_eq!([x.matches("continuous").count(), x.matches("w:start=\"5\"").count(), x.matches("<w:vAlign").count()], [1, 1, 2], "{x}");
    assert!(x.find("continuous").unwrap() < x.find(">b<").unwrap());
}

#[test]
fn rows_with_gaps_at_their_ends_keep_their_place_and_their_settings() {
    let cell = |pr: &str, t: &str| format!("<w:tc><w:tcPr><w:tcW w:w=\"1000\" w:type=\"dxa\"/>{pr}</w:tcPr>{}</w:tc>", p("", t));
    let t = format!(
        "<w:tbl><w:tblPr><w:tblpPr w:tblpX=\"100\" w:tblpY=\"200\"/><w:bidiVisual/><w:tblW w:w=\"4000\" w:type=\"dxa\"/><w:tblCaption w:val=\"Costs\"/></w:tblPr><w:tblGrid><w:gridCol w:w=\"1000\"/><w:gridCol w:w=\"1000\"/><w:gridCol w:w=\"1000\"/><w:gridCol w:w=\"1000\"/></w:tblGrid>\
         <w:tr>{}{}{}{}</w:tr><w:tr><w:trPr><w:gridBefore w:val=\"2\"/><w:gridAfter w:val=\"1\"/><w:wBefore w:w=\"2000\" w:type=\"dxa\"/></w:trPr>{}</w:tr></w:tbl>{}",
        cell("", "a"),
        cell("", "b"),
        cell("<w:hMerge w:val=\"restart\"/>", "c"),
        cell("<w:hMerge/>", ""),
        cell("<w:shd w:val=\"clear\" w:fill=\"FF0000\"/><w:noWrap/><w:hideMark/>", "e"),
        p("", "z")
    );
    let d = read(&t, &[]);
    let table = d.paras[0].table.as_ref().unwrap();
    assert_eq!(table.rows, [["a", "b", "c", ""], ["", "", "e", ""]]);
    assert_eq!(table.spans, [((0, 2), (1, 2)), ((1, 0), (1, 2))]);
    let x = body(&d);
    for s in ["<w:tblpPr ", "<w:bidiVisual/><w:tblW ", "<w:tblCaption ", "<w:gridBefore w:val=\"2\"/><w:gridAfter w:val=\"1\"/>", "<w:wBefore ", "<w:noWrap/>", "<w:hideMark/></w:tcPr>"] {
        assert!(x.contains(s), "{s} is not in {x}");
    }
    assert_eq!(x.matches("<w:tc>").count(), 4);
    let again = docx::read(&docx::write(&d), false, true).unwrap();
    let back = again.paras[0].table.as_ref().unwrap();
    let (a, b) = (back.place.as_ref().unwrap(), table.place.as_ref().unwrap());
    assert_eq!((&back.rows, &back.spans, &a.gaps, &a.more, &a.row_more, &a.cell_more), (&table.rows, &table.spans, &b.gaps, &b.more, &b.row_more, &b.cell_more));
    // A row over it, and a column in front: the gap moves with its cells.
    let mut e = WordEdit::new(d);
    let at = Pos::new(Addr::cell(0, 0, 0, 0), 0);
    e.select(at, at);
    e.insert_row(false);
    let x = body(&e.doc);
    let last = &x[x.rfind("<w:tr>").unwrap()..];
    assert!(last.contains("<w:gridBefore w:val=\"2\"/>") && last.contains("<w:noWrap/>") && x.matches("<w:gridBefore").count() == 1, "{x}");
}

#[test]
fn each_section_has_its_own_headers_for_first_and_even_pages() {
    let r = |kind: &str, n: &str| format!("<w:headerReference w:type=\"{kind}\" r:id=\"{n}\"/>");
    let end = |s: String| format!("<w:p><w:pPr><w:sectPr>{s}</w:sectPr></w:pPr></w:p>");
    let b = [
        p("", "1"),
        end(r("default", "a")),
        p("", "2"),
        end(format!("{}{}{}<w:titlePg/>", r("default", "b"), r("first", "c"), r("even", "d"))),
        p("", "3"),
        end(String::new()),
        p("", "4"),
        format!("<w:sectPr>{}</w:sectPr>", r("default", "e")),
    ]
    .concat();
    let d = read(&b, &[("a", "A"), ("b", "B"), ("c", "C"), ("d", "D"), ("e", "")]);
    let check = |d: &Doc| {
        assert!(!d.first_page && d.even_odd);
        let at = |page, section, opens| hf::text_of(d, false, hf::kind_at(d, page, section, opens), section).to_string();
        assert_eq!([at(1, 0, true), at(2, 0, false)], ["A", ""]);
        assert_eq!([at(3, 1, true), at(4, 1, false), at(5, 1, false)], ["C", "D", "B"]);
        // The next section names nothing: it goes on with these. The last one has an empty header.
        assert_eq!([at(6, 2, true), at(7, 2, false), at(9, 3, true)], ["D", "B", ""]);
    };
    check(&d);
    check(&docx::read(&docx::write(&d), false, true).unwrap());
    check(&odt::read(&odt::write(&d), false).unwrap());
    check(&rtf::read(&rtf::write(&d)).unwrap());
}
