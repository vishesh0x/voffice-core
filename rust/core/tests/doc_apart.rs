//! An app that shows a text as paragraphs, pictures and text boxes has the pictures and the text boxes of the page as paragraphs
//! of their own. A save puts them back where the file had them.

use documents_core::doc::geo::Art;
use documents_core::doc::object::Shown;
use documents_core::doc::{odt, show, Doc, Para};

const HEAD: &str = r##"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.text"><office:styles><style:default-style style:family="graphic"><style:graphic-properties draw:fill-color="#729fcf" svg:stroke-color="#3465a4"/></style:default-style></office:styles><office:automatic-styles>
<style:page-layout style:name="pm"><style:page-layout-properties fo:page-width="600pt" fo:page-height="842pt" fo:margin="50pt"/></style:page-layout>
<style:style style:name="fr1" style:family="graphic"><style:graphic-properties style:wrap="parallel" style:horizontal-pos="right" style:horizontal-rel="page-content" style:vertical-pos="from-top" style:vertical-rel="paragraph" fo:background-color="#eeeeee"/></style:style>
<style:style style:name="fr2" style:family="graphic"><style:graphic-properties style:wrap="parallel" style:horizontal-pos="right" style:horizontal-rel="page-content" style:vertical-pos="from-top" style:vertical-rel="paragraph"/></style:style>
</office:automatic-styles><office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm"/></office:master-styles><office:body><office:text>"##;
const PIXEL: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

fn read(body: &str) -> Doc {
    odt::read_whole(format!("{HEAD}{body}</office:text></office:body></office:document>").as_bytes()).unwrap()
}

fn rect(at: &str) -> String {
    format!(r##"<draw:rect text:anchor-type="paragraph" svg:x="{at}" svg:y="5pt" svg:width="40pt" svg:height="20pt"/>"##)
}

fn boxed(text: &str) -> String {
    format!(r##"<draw:frame draw:style-name="fr1" text:anchor-type="paragraph" svg:y="12pt" svg:width="150pt"><draw:text-box fo:min-height="40pt"><text:p>{text}</text:p><text:p>Two</text:p></draw:text-box></draw:frame>"##)
}

fn picture() -> String {
    format!(r##"<draw:frame draw:style-name="fr2" text:anchor-type="paragraph" svg:y="2pt" svg:width="100pt" svg:height="100pt"><draw:image><office:binary-data>{PIXEL}</office:binary-data></draw:image></draw:frame>"##)
}

/// A bookmark, a shape, a text box, a shape and a picture at one paragraph, and a paragraph after it.
fn all() -> Doc {
    let d = read(&format!(r#"<text:p>Be{}{}{}{}fore</text:p><text:p><text:bookmark text:name="B"/>After</text:p>"#, rect("1pt"), boxed("In the box"), rect("2pt"), picture()));
    assert_eq!((d.paras.len(), d.paras[0].floats().len()), (2, 4));
    d
}

fn same(a: &Doc, b: &Doc) {
    assert_eq!(a.paras, b.paras);
    assert_eq!(a.bookmarks, b.bookmarks);
}

#[test]
fn text_boxes_and_pictures_are_paragraphs_and_shapes_stay() {
    let whole = all();
    let d = whole.clone().apart();
    assert_eq!(d.paras.len(), 4);
    assert_eq!((d.paras[0].text().as_str(), d.paras[0].floats().len()), ("Before", 2));
    let b = d.paras[1].text_box.as_ref().unwrap();
    assert_eq!((b.text.as_str(), b.shape, b.fill), ("In the box\nTwo", 0, 0xFFEE_EEEE_u32 as i32));
    let im = d.paras[2].image.as_ref().unwrap();
    assert!((im.frac - 0.2).abs() < 1e-3, "{}", im.frac);
    assert_eq!(d.bookmarks[0].para, Some(3));
    // Each has the look and the place of the file.
    for k in [1, 2] {
        let s = show::whole(&d.paras[k], &d.looks).unwrap();
        assert!(s.pieces == 1 && s.scene.around.is_some(), "{k}");
    }
    same(&d.together(true), &whole);
}

#[test]
fn what_the_person_changed_goes_into_the_object() {
    let mut d = all().apart();
    d.paras[1].text_box.as_mut().unwrap().text = "New\nlines\nhere".into();
    d.paras[2].image.as_mut().unwrap().frac = 0.4;
    let d = d.together(true);
    assert_eq!(d.paras.len(), 2);
    let f = d.paras[0].floats();
    let Art::Shapes(s) = &f[1].art else { panic!() };
    assert_eq!(s.parts[0].text.iter().map(Para::text).collect::<Vec<_>>(), ["New", "lines", "here"]);
    assert_eq!((f[3].w.round(), f[3].h.round(), f[3].y.by.round()), (200.0, 200.0, 2.0));
    let back = odt::read_whole(&odt::write(&d)).unwrap();
    assert_eq!(back.clone().apart().paras[1].text_box.as_ref().unwrap().text, "New\nlines\nhere");
}

#[test]
fn a_deleted_box_is_gone_and_one_without_its_paragraph_gets_one() {
    let mut d = all().apart();
    d.paras.remove(2);
    assert_eq!(d.clone().together(true).paras[0].floats().len(), 3);
    d.paras.remove(0);
    let d = d.together(true);
    assert_eq!((d.paras.len(), d.paras[0].floats().len(), d.paras[1].text().as_str()), (2, 1, "After"));
}

#[test]
fn the_end_of_a_section_stays_after_the_box() {
    let mut whole = all();
    whole.paras[0].section_break = true;
    let d = whole.clone().apart();
    assert_eq!(d.paras.iter().map(|p| p.section_break).collect::<Vec<_>>(), [false, false, true, false]);
    same(&d.together(true), &whole);
}

#[test]
fn objects_of_a_word_file_stay_for_a_word_file_and_go_to_an_odt_file() {
    use documents_core::doc::docx;
    let word = docx::write(&all());
    let d = docx::read(&word, false, false).unwrap();
    assert!(d.paras.iter().any(|p| p.objects.iter().any(|h| matches!(h.shown, Shown::Text(_)))));
    same(&d.clone().together(false), &d);
    let back = odt::read_whole(&odt::write(&d.together(true))).unwrap();
    assert_eq!(back.paras[0].floats().len(), 4, "{:?}", back.paras.iter().map(Para::text).collect::<Vec<_>>());
}
