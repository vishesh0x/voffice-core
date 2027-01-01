//! Column breaks: the text after one starts at the top of the next column, and a save keeps the break in each format.
use documents_core::doc::{docx, odt, rtf, Doc, Looks, PStyle, Para, Run};
use std::io::{Cursor, Read, Write};

const NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";
const COL: &str = "<w:r><w:br w:type=\"column\"/></w:r>";
const PAGE: &str = "<w:r><w:br w:type=\"page\"/></w:r>";

fn file(body: &str) -> Vec<u8> {
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>";
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (n, d) in [
        ("[Content_Types].xml", format!("{head}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/></Types>")),
        ("_rels/.rels", format!("{head}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"a\" Type=\"{rel}\" Target=\"word/document.xml\"/></Relationships>")),
        ("word/document.xml", format!("{head}<w:document {NS}><w:body>{body}<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:cols w:num=\"2\" w:space=\"720\"/></w:sectPr></w:body></w:document>")),
    ] {
        z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(d.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn body_of(file: &[u8]) -> String {
    let mut z = zip::ZipArchive::new(Cursor::new(file)).unwrap();
    let mut s = String::new();
    z.by_name("word/document.xml").unwrap().read_to_string(&mut s).unwrap();
    s[s.find("<w:body>").unwrap()..].to_string()
}

fn p(inner: &str) -> String {
    format!("<w:p>{inner}</w:p>")
}

fn t(text: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

/// The text of each paragraph with where it starts: "" for after the one before, "page" or "column".
fn seen(d: &Doc) -> Vec<(String, &'static str)> {
    d.paras.iter().map(|p| (if p.table.is_some() { "table".into() } else { p.text() }, if !p.page_break { "" } else if p.col_break { "column" } else { "page" })).collect()
}

fn same(d: &Doc, want: &[(&str, &str)], what: &str) {
    let got = seen(d);
    assert_eq!(got.iter().map(|(a, b)| (a.as_str(), *b)).collect::<Vec<_>>(), want, "{what}");
}

/// The file as it is read, and after one and two saves, with the objects of the page and without.
fn each(body: &str, check: impl Fn(&Doc, &str)) {
    for whole in [true, false] {
        let read = |b: &[u8]| if whole { docx::read_whole(b, false, false) } else { docx::read(b, false, false) }.unwrap();
        let mut d = read(&file(body));
        for k in 0..3 {
            check(&d, &format!("whole {whole}, save {k}"));
            let out = docx::write(&d);
            assert_eq!(body_of(&out).matches("w:type=\"column\"").count(), body.matches("w:type=\"column\"").count(), "{}", body_of(&out));
            d = read(&out);
        }
    }
}

#[test]
fn text_after_a_column_break_goes_to_the_next_column() {
    each(&(p(&(t("One") + COL + &t("Two"))) + &p(&t("End"))), |d, w| {
        same(d, &[("One", ""), ("Two", "column"), ("End", "")], w);
        assert!(d.paras[1].joined, "one paragraph of the file");
        assert_eq!(body_of(&docx::write(d)).matches("<w:p>").count(), 2);
    });
    each(&(p(&t("One")) + &p(&(COL.to_string() + &t("Two"))) + &p(&t("End"))), |d, w| {
        same(d, &[("One", ""), ("Two", "column"), ("End", "")], w);
        assert!(!d.paras[1].joined);
    });
    // In one run, with a page break too.
    each(&p("<w:r><w:t>One</w:t><w:br w:type=\"column\"/><w:t>Two</w:t><w:br w:type=\"page\"/><w:t>Three</w:t></w:r>"), |d, w| same(d, &[("One", ""), ("Two", "column"), ("Three", "page")], w));
}

/// Word and LibreOffice: the end of the paragraph stands after the break, so there is an empty line at the top of the column.
#[test]
fn an_empty_line_stays_after_a_column_break_at_the_end() {
    each(&(p(&(t("One") + COL)) + &p(&t("Two"))), |d, w| same(d, &[("One", ""), ("", "column"), ("Two", "")], w));
    each(&(p(&t("One")) + &p(COL) + &p(&t("Two"))), |d, w| same(d, &[("One", ""), ("", "column"), ("Two", "")], w));
    each(&(p(&t("One")) + &p(&(COL.to_string() + COL)) + &p(&t("Two"))), |d, w| same(d, &[("One", ""), ("", "column"), ("", "column"), ("Two", "")], w));
}

#[test]
fn a_page_break_and_a_column_break_both_stay() {
    each(&(p(&t("One")) + &p(&format!("<w:pPr><w:pageBreakBefore/></w:pPr>{COL}{}", t("Two")))), |d, w| same(d, &[("One", ""), ("", "page"), ("Two", "column")], w));
    each(&(p(&t("One")) + &p(PAGE) + &p(&(COL.to_string() + &t("Two")))), |d, w| same(d, &[("One", ""), ("", "page"), ("Two", "column")], w));
}

#[test]
fn a_column_break_in_a_list_item_makes_no_new_number() {
    let item = |s: &str| p(&format!("<w:pPr><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr></w:pPr>{s}"));
    each(&(item(&(t("One") + COL + &t("two"))) + &item(&t("Three"))), |d, w| same(d, &[("Onetwo", ""), ("Three", "column")], w));
}

#[test]
fn a_table_after_a_column_break_in_a_file_of_the_editor() {
    let table = "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"3000\"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>Cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl>";
    let mut d = docx::read_whole(&file(&(p(&t("One")) + table + &p(&t("End")))), false, false).unwrap();
    (d.paras[1].page_break, d.paras[1].col_break) = (true, true);
    let back = docx::read_whole(&docx::write(&d), false, false).unwrap();
    same(&back, &[("One", ""), ("", "column"), ("table", ""), ("End", "")], "a paragraph must hold the break");
}

fn small() -> Doc {
    let mut d = Doc::new(["One", "Two", "Three"].iter().map(|s| Para::new(PStyle::Body, vec![Run::plain(*s)])).collect(), Looks::default_looks());
    (d.paras[1].page_break, d.paras[1].col_break) = (true, true);
    d.paras[2].page_break = true;
    d
}

#[test]
fn each_format_keeps_column_breaks() {
    let want = [("One", ""), ("Two", "column"), ("Three", "page")];
    same(&docx::read(&docx::write(&small()), false, false).unwrap(), &want, "docx");
    same(&odt::read(&odt::write(&small()), false).unwrap(), &want, "odt");
    same(&rtf::read(&rtf::write(&small())).unwrap(), &want, "rtf");
}

#[test]
fn rich_text_files_have_column_breaks() {
    same(&rtf::read(br"{\rtf1\ansi One\column Two\par\pard Three\page\pard Four\par}").unwrap(), &[("One", ""), ("Two", "column"), ("Three", ""), ("Four", "page")], "rtf");
}

#[test]
fn text_files_have_breaks_before_and_after() {
    let style = |n: &str, b: &str| format!("<style:style style:name=\"{n}\" style:family=\"paragraph\"><style:paragraph-properties {b}/></style:style>");
    let text = |n: &str, s: &str| format!("<text:p text:style-name=\"{n}\">{s}</text:p>");
    let src = format!(
        "<office:document office:mimetype=\"application/vnd.oasis.opendocument.text\"><office:automatic-styles>{}{}{}{}{}</office:automatic-styles><office:body><office:text>{}{}{}{}{}{}</office:text></office:body></office:document>",
        style("N", ""),
        style("C", "fo:break-before=\"column\""),
        style("P", "fo:break-before=\"page\""),
        style("AC", "fo:break-after=\"column\""),
        style("AP", "fo:break-after=\"page\""),
        text("N", "One"),
        text("C", "Two"),
        text("P", "Three"),
        text("AC", "Four"),
        text("AP", "Five"),
        text("N", "Six"),
    );
    let d = odt::read(src.as_bytes(), false).unwrap();
    let want = [("One", ""), ("Two", "column"), ("Three", "page"), ("Four", ""), ("Five", "column"), ("Six", "page")];
    same(&d, &want, "read");
    same(&odt::read(&odt::write(&d), false).unwrap(), &want, "saved");
    same(&docx::read(&docx::write(&d), false, false).unwrap(), &want, "saved as Word");
}

#[test]
fn tables_of_text_files_keep_their_breaks() {
    let style = |n: &str, kind: &str, b: &str| format!("<style:style style:name=\"{n}\" style:family=\"{kind}\"><style:{kind}-properties {b}/></style:style>");
    let table = |n: &str| format!("<table:table table:style-name=\"{n}\"><table:table-column/><table:table-row><table:table-cell><text:p text:style-name=\"AP\">Cell</text:p></table:table-cell></table:table-row></table:table>");
    let src = format!(
        "<office:document office:mimetype=\"application/vnd.oasis.opendocument.text\"><office:automatic-styles>{}{}{}</office:automatic-styles><office:body><office:text><text:p>One</text:p>{}<text:p>Two</text:p>{}<text:p>Three</text:p></office:text></office:body></office:document>",
        style("T1", "table", "fo:break-before=\"page\""),
        style("T2", "table", "fo:break-before=\"column\" fo:break-after=\"page\""),
        style("AP", "paragraph", "fo:break-after=\"page\""),
        table("T1"),
        table("T2"),
    );
    let d = odt::read(src.as_bytes(), false).unwrap();
    let want = [("One", ""), ("table", "page"), ("Two", ""), ("table", "column"), ("Three", "page")];
    same(&d, &want, "read");
    same(&odt::read(&odt::write(&d), false).unwrap(), &want, "saved");
    same(&rtf::read(&rtf::write(&d)).unwrap(), &want, "saved as rich text");
}
