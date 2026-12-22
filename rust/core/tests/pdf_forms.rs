use documents_core::pdf::*;
use documents_core::pdf_forms::*;
use documents_core::pdf_text::search;
use std::collections::BTreeMap;

const FORM: &[u8] = include_bytes!("fixtures/form.pdf");

fn values(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

fn field(fields: &[FormField], name: &str) -> FormField {
    fields.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("no field {name}")).clone()
}

#[test]
fn fields_are_listed_with_kind_value_options_and_page() {
    let f = read_fields(FORM).unwrap();
    assert_eq!(f.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), vec!["name", "email", "notes", "agree", "size", "color", "lang"]);
    assert_eq!((field(&f, "name").kind, field(&f, "name").value.as_str()), (FieldKind::Text, "Old name"));
    assert!(field(&f, "notes").multiline && !field(&f, "name").multiline);
    assert_eq!((field(&f, "agree").kind, field(&f, "agree").value.as_str()), (FieldKind::Check, "false"));
    let size = field(&f, "size");
    assert_eq!((size.kind, size.value.as_str(), size.options), (FieldKind::Radio, "M", vec!["S".to_string(), "M".into(), "L".into()]));
    let color = field(&f, "color");
    assert_eq!((color.kind, color.value.as_str(), color.options), (FieldKind::Choice, "Red", vec!["Red".to_string(), "Green".into(), "Blue".into()]));
    assert!(f.iter().all(|x| x.page == 0 && !x.read_only));
    assert!(read_fields(&ScanPdfDoc::new()).unwrap().is_empty());
}

struct ScanPdfDoc;
impl ScanPdfDoc {
    fn new() -> Vec<u8> {
        let mut s = ScanPdf::new();
        s.add_jpeg_page(include_bytes!("fixtures/tiny_rgb.jpg"), false, &[]).unwrap();
        s.finish().unwrap()
    }
}

#[test]
fn fill_sets_values_and_they_read_back() {
    let r = fill(
        FORM,
        &values(&[("name", "Ada Lovelace é"), ("email", "ada@example.org"), ("notes", "one\ntwo"), ("agree", "true"), ("size", "L"), ("color", "Blue"), ("lang", "Deutsch")]),
        false,
    )
    .unwrap();
    assert!(r.skipped.is_empty());
    let f = read_fields(&r.bytes).unwrap();
    assert_eq!(field(&f, "name").value, "Ada Lovelace é");
    assert_eq!(field(&f, "notes").value, "one\ntwo");
    assert_eq!(field(&f, "agree").value, "true");
    assert_eq!(field(&f, "size").value, "L");
    assert_eq!(field(&f, "color").value, "Blue");
    assert_eq!(field(&f, "lang").value, "Deutsch");
    // The drawn appearance is real text, so a viewer that does not regenerate appearances still shows it.
    assert_eq!(search(&r.bytes, "Ada Lovelace").unwrap().len(), 0, "widget appearances are not page content until flattened");
    let again = fill(&r.bytes, &values(&[("agree", "false"), ("name", "")]), false).unwrap();
    let f = read_fields(&again.bytes).unwrap();
    assert_eq!((field(&f, "agree").value.as_str(), field(&f, "name").value.as_str()), ("false", ""));
}

#[test]
fn what_cannot_be_drawn_or_set_is_reported() {
    let r = fill(FORM, &values(&[("name", "水 Unicode"), ("color", "Purple"), ("size", "XL"), ("email", "ok@example.org")]), true).unwrap();
    assert_eq!(r.skipped, vec!["name", "size", "color"], "in field order: non-Latin text, an unknown radio value and an unknown choice");
    // Nothing is flattened while something is skipped, so the form is still there.
    let f = read_fields(&r.bytes).unwrap();
    assert_eq!(f.len(), 7);
    assert_eq!(field(&f, "email").value, "ok@example.org");
}

#[test]
fn flatten_burns_the_values_into_the_pages() {
    let r = fill(FORM, &values(&[("name", "Ada Lovelace"), ("email", "ada@example.org"), ("notes", "a long note that has to be wrapped inside the box because it is long"), ("agree", "true"), ("size", "S"), ("color", "Green")]), true).unwrap();
    assert!(r.skipped.is_empty());
    assert!(read_fields(&r.bytes).unwrap().is_empty(), "no fields left");
    assert_eq!(page_count(&r.bytes).unwrap(), 1);
    assert_eq!(search(&r.bytes, "Ada Lovelace").unwrap().len(), 1, "now it is page content");
    assert_eq!(search(&r.bytes, "ada@example.org").unwrap().len(), 1);
    assert_eq!(search(&r.bytes, "Green").unwrap().len(), 1);
    assert!(search(&r.bytes, "inside the box").unwrap().len() <= 1);
    let d = lopdf::Document::load_mem(&r.bytes).unwrap();
    let page = *d.get_pages().values().next().unwrap();
    assert!(d.get_dictionary(page).unwrap().get(b"Annots").is_err(), "the widgets are gone");
}

#[test]
fn documents_without_a_form_are_refused_and_other_values_ignored() {
    assert_eq!(fill(&ScanPdfDoc::new(), &values(&[("x", "y")]), false).err().unwrap(), "This PDF has no form fields.");
    let r = fill(FORM, &values(&[("not a field", "x")]), false).unwrap();
    assert!(r.skipped.is_empty());
    assert_eq!(field(&read_fields(&r.bytes).unwrap(), "name").value, "Old name");
}

#[test]
fn a_picture_draws_text_the_standard_font_cannot() {
    let f = read_fields(FORM).unwrap();
    let name = field(&f, "name");
    assert!(name.width > 20.0 && name.height > 5.0, "field size is reported: {}x{}", name.width, name.height);
    let (w, h) = (40u32, 10u32);
    let pic = FieldPicture { rgba: vec![0, 0, 0, 255].repeat((w * h) as usize), width: w, height: h };
    let pics: BTreeMap<String, FieldPicture> = [("name".to_string(), pic.clone()), ("color".to_string(), pic)].into();
    let vals = values(&[("name", "नमस्ते दुनिया"), ("email", "ok@example.org")]);
    let r = fill_with(FORM, &vals, false, &pics).unwrap();
    assert!(r.skipped.is_empty(), "{:?}", r.skipped);
    assert_eq!(field(&read_fields(&r.bytes).unwrap(), "name").value, "नमस्ते दुनिया", "the value is still the real text");
    // Flattened, the picture stays on the page and the form goes away.
    let flat = fill_with(FORM, &vals, true, &pics).unwrap();
    assert!(flat.skipped.is_empty());
    assert!(read_fields(&flat.bytes).unwrap().is_empty());
    let hay = String::from_utf8_lossy(&flat.bytes);
    assert!(hay.contains("/Image"), "the picture is in the file");
    // Without a picture the field is still reported, as before.
    assert_eq!(fill_with(FORM, &vals, true, &BTreeMap::new()).unwrap().skipped, vec!["name"]);
}

#[test]
fn date_fields_report_their_acrobat_format() {
    // A one-field form whose /AA carries Acrobat's date format action, as Acrobat/LibreOffice write it.
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] >> >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Annots [4 0 R] >>",
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (dob) /V (17/12/2026) /Rect [50 700 250 724] /DA (/Helv 12 Tf 0 g) \
           /AA << /F << /S /JavaScript /JS (AFDate_FormatEx\\(\"dd/mm/yyyy\"\\);) >> \
                  /K << /S /JavaScript /JS (AFDate_KeystrokeEx\\(\"dd/mm/yyyy\"\\);) >> >> >>",
    ];
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objs.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend(format!("{} 0 obj\n{body}\nendobj\n", i + 1).bytes());
    }
    let xref = pdf.len();
    pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
    for o in &offsets {
        pdf.extend(format!("{o:010} 00000 n \n").bytes());
    }
    pdf.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).bytes());
    let f = read_fields(&pdf).unwrap();
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].date_format, "dd/mm/yyyy");
    assert_eq!(f[0].value, "17/12/2026");
    // Ordinary fields have no date format.
    assert!(read_fields(FORM).unwrap().iter().all(|x| x.date_format.is_empty()));
}

#[test]
fn a_field_has_its_name_for_people_from_the_tooltip() {
    // Real forms name fields with codes; /TU holds the words people read ("Your first name").
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R 5 0 R] >> >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Annots [4 0 R 5 0 R] >>",
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (f1_01[0]) /TU (Your first name) /Rect [50 700 250 724] /DA (/Helv 12 Tf 0 g) >>",
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (f1_02[0]) /TU (   ) /Rect [50 660 250 684] /DA (/Helv 12 Tf 0 g) >>",
    ];
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objs.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend(format!("{} 0 obj\n{body}\nendobj\n", i + 1).bytes());
    }
    let xref = pdf.len();
    pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
    for o in &offsets {
        pdf.extend(format!("{o:010} 00000 n \n").bytes());
    }
    pdf.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).bytes());
    let f = read_fields(&pdf).unwrap();
    assert_eq!(field(&f, "f1_01[0]").alt_name, "Your first name");
    assert_eq!(field(&f, "f1_02[0]").alt_name, "", "a blank tooltip is no name");
}
