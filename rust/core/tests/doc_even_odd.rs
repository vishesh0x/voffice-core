//! Different odd and even pages: the even pages' header and footer, through .docx (w:evenAndOddHeaders, w:type="even") and
//! .odt (style:header-left / style:footer-left), as Word and Writer keep them.
use documents_core::doc::{docx, hf, odt, Doc, Looks, PStyle, Para};
use std::io::{Cursor, Read};

fn part(bytes: &[u8], name: &str) -> Option<String> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    let mut f = z.by_name(name).ok()?;
    let mut s = String::new();
    f.read_to_string(&mut s).ok()?;
    Some(s)
}

fn doc(first: bool) -> Doc {
    let mut d = Doc::new(vec![Para::text_para(PStyle::Body, "One"), Para::text_para(PStyle::Body, "Two")], Looks::default_looks());
    d.header = "Odd head".into();
    d.footer = "Odd foot {PAGE}".into();
    d.even_odd = true;
    d.even_header = "Even head".into();
    d.even_footer = "{PAGE}\tEven foot".into();
    if first {
        d.first_page = true;
        d.first_header = "First head".into();
        d.first_footer = "First foot".into();
    }
    d
}

fn same_hf(a: &Doc, b: &Doc) {
    assert_eq!((b.even_odd, &b.even_header, &b.even_footer), (a.even_odd, &a.even_header, &a.even_footer));
    assert_eq!((&b.header, &b.footer), (&a.header, &a.footer));
    assert_eq!((b.first_page, &b.first_header, &b.first_footer), (a.first_page, &a.first_header, &a.first_footer));
}

#[test]
fn docx_keeps_the_even_pages_header_and_footer() {
    for first in [false, true] {
        let d = doc(first);
        let bytes = docx::write(&d);
        assert!(part(&bytes, "word/settings.xml").unwrap().contains("<w:evenAndOddHeaders/>"));
        let body = part(&bytes, "word/document.xml").unwrap();
        assert!(body.contains("<w:headerReference w:type=\"even\"") && body.contains("<w:footerReference w:type=\"even\""));
        assert!(part(&bytes, "word/header3.xml").unwrap().contains("Even head"));
        assert!(part(&bytes, "[Content_Types].xml").unwrap().contains("/word/settings.xml"));
        let back = docx::read(&bytes, false, false).unwrap();
        same_hf(&d, &back);
    }
}

#[test]
fn odt_keeps_the_even_pages_header_and_footer() {
    for first in [false, true] {
        let d = doc(first);
        let bytes = odt::write(&d);
        let styles = part(&bytes, "styles.xml").unwrap();
        // ODF order: the plain part, then the left (even) part, then the first page's.
        let (h, l) = (styles.find("<style:header>").unwrap(), styles.find("<style:header-left>").unwrap());
        assert!(h < l);
        if first {
            assert!(l < styles.find("<style:header-first>").unwrap());
        }
        assert!(styles.contains("<style:footer-left>"));
        let back = odt::read(&bytes, false).unwrap();
        same_hf(&d, &back);
    }
}

#[test]
fn only_an_even_header_still_writes_the_plain_one() {
    let mut d = doc(false);
    d.header.clear();
    d.footer.clear();
    let back = odt::read(&odt::write(&d), false).unwrap();
    same_hf(&d, &back);
}

#[test]
fn a_document_without_even_pages_is_written_as_before() {
    let mut d = doc(false);
    d.even_odd = false;
    let bytes = docx::write(&d);
    assert!(!part(&bytes, "word/settings.xml").unwrap().contains("evenAndOddHeaders") && part(&bytes, "word/header3.xml").is_none());
    assert!(!part(&bytes, "word/document.xml").unwrap().contains("w:type=\"even\""));
    assert!(!docx::read(&bytes, false, false).unwrap().even_odd);
    let o = odt::write(&d);
    assert!(!part(&o, "styles.xml").unwrap().contains("header-left"));
    assert!(!odt::read(&o, false).unwrap().even_odd);
}

#[test]
fn even_headers_without_the_setting_are_not_used() {
    // Word shows the even pages' parts only while settings.xml turns them on.
    let d = doc(false);
    let bytes = docx::write(&d);
    let mut z = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        let name = f.name().unwrap().to_string();
        let mut b = Vec::new();
        f.read_to_end(&mut b).unwrap();
        if name == "word/settings.xml" {
            b = b"<?xml version=\"1.0\"?><w:settings xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:evenAndOddHeaders w:val=\"0\"/></w:settings>".to_vec();
        }
        out.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut out, &b).unwrap();
    }
    let back = docx::read(&out.finish().unwrap().into_inner(), false, false).unwrap();
    assert!(!back.even_odd);
    assert_eq!(back.header, "Odd head");
}

#[test]
fn each_page_takes_its_header() {
    let d = doc(true);
    let heads: Vec<&str> = (1..=4).map(|p| hf::header_on(&d, p)).collect();
    assert_eq!(heads, ["First head", "Even head", "Odd head", "Even head"]);
    assert_eq!(hf::footer_on(&d, 3), "Odd foot {PAGE}");
}

#[test]
fn mail_merge_fills_the_even_pages_header() {
    let mut d = doc(false);
    d.even_header = "For «N»".into();
    let out = documents_core::office_more::merge_doc(&d, &[vec![("N".to_string(), "A".to_string())]]);
    assert!(out.even_odd);
    assert_eq!(out.even_header, "For A");
    assert_eq!(documents_core::office_more::merge_doc_field_names(&d), ["N"]);
}
