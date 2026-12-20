//! Slide files that are damaged, crafted, or written by other producers: each case is made from
//! `fixtures/slides/base.pptx` (written by python-pptx, see `make_base.py`) by one change, then opened, read, saved and
//! opened again through the real `.pptx` editor. Every deck must be safe to draw (see `drawable`), and the content that
//! the change did not touch must still be there. The full list of cases is in voffice-robustness/slides.md.

use documents_core::slides::model::{read_entries, write_entries, Deck, DeckEditor, Entries};
use documents_core::slides::pptx::PptxDoc;
use std::time::{Duration, Instant};

fn base() -> Entries {
    let b = std::fs::read(format!("{}/tests/fixtures/slides/base.pptx", env!("CARGO_MANIFEST_DIR"))).unwrap();
    read_entries(&b).unwrap()
}
fn get(e: &Entries, name: &str) -> String {
    String::from_utf8(e.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("{name}")).1.clone()).unwrap()
}
fn put(e: &mut Entries, name: &str, s: impl Into<Vec<u8>>) {
    let b = s.into();
    match e.iter_mut().find(|(n, _)| n == name) {
        Some(slot) => slot.1 = b,
        None => e.push((name.into(), b)),
    }
}
fn edit(e: &mut Entries, name: &str, from: &str, to: &str) {
    let s = get(e, name);
    assert!(s.contains(from), "{name} has no {from}");
    put(e, name, s.replacen(from, to, 1));
}
fn drop_part(e: &mut Entries, name: &str) {
    e.retain(|(n, _)| n != name);
}
fn rename(e: &mut Entries, from: &str, to: &str) {
    e.iter_mut().find(|(n, _)| n == from).unwrap().0 = to.into();
}

const S1: &str = "ppt/slides/slide1.xml";
const S3: &str = "ppt/slides/slide3.xml";
const S4: &str = "ppt/slides/slide4.xml";
const PRES: &str = "ppt/presentation.xml";
const PRES_RELS: &str = "ppt/_rels/presentation.xml.rels";

/// Every number of the deck can be drawn.
fn drawable(d: &Deck) -> Result<(), String> {
    let f = |v: f32| v.is_finite();
    if !(f(d.w_pt) && f(d.h_pt) && (7.0..=15_000.0).contains(&d.w_pt) && (7.0..=15_000.0).contains(&d.h_pt)) {
        return Err(format!("slide size {} x {}", d.w_pt, d.h_pt));
    }
    for (i, s) in d.slides.iter().enumerate() {
        for sh in &s.shapes {
            let at = format!("slide {i} {}", sh.geom);
            for v in [sh.x, sh.y, sh.w, sh.h, sh.rotation, sh.line_w] {
                if !f(v) || v.abs() > 1000.0 {
                    return Err(format!("{at}: {v}"));
                }
            }
            if sh.w < 0.0 || sh.h < 0.0 || !(0.0..360.0).contains(&sh.rotation) || sh.line_w < 0.0 {
                return Err(format!("{at}: box {} {} rot {} line {}", sh.w, sh.h, sh.rotation, sh.line_w));
            }
            for l in &sh.lines {
                if !(1.0..=4000.0).contains(&l.size_pt) || !f(l.spacing) || l.spacing <= 0.0 || !(0..=8).contains(&l.level) {
                    return Err(format!("{at}: line {} {} {}", l.size_pt, l.spacing, l.level));
                }
            }
            if let Some(t) = &sh.table {
                let w = t.first().map_or(0, |r| r.len());
                if w == 0 || t.iter().any(|r| r.len() != w) {
                    return Err(format!("{at}: table not rectangular"));
                }
            }
            if let Some(c) = &sh.crop {
                if c.left + c.right >= 1.0 || c.top + c.bottom >= 1.0 {
                    return Err(format!("{at}: crop {c:?}"));
                }
            }
            if sh.chart.as_ref().is_some_and(|c| c.series.iter().any(|(_, v)| v.iter().any(|x| !x.is_finite()))) {
                return Err(format!("{at}: chart value"));
            }
        }
    }
    Ok(())
}

/// Opens, reads every slide's objects, saves and opens the save again, on a thread with the small stack that
/// Android gives its worker threads. Returns the deck as first read.
fn open(e: &Entries) -> Result<Deck, String> {
    let bytes = write_entries(e, false);
    std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(move || {
            let mut doc = PptxDoc::from_bytes(&bytes)?;
            let d = doc.deck();
            drawable(&d)?;
            for i in 0..d.slides.len() {
                let _ = doc.objects(i as i32);
            }
            let saved = doc.write();
            let mut again = PptxDoc::from_bytes(&saved).map_err(|e| format!("the saved file does not open: {e}"))?;
            let d2 = again.deck();
            if d2.slides.len() != d.slides.len() {
                return Err(format!("saving changed the slide count {} -> {}", d.slides.len(), d2.slides.len()));
            }
            Ok(d)
        })
        .unwrap()
        .join()
        .map_err(|_| "panic".to_string())?
}
fn texts(d: &Deck) -> Vec<String> {
    d.slides.iter().flat_map(|s| s.shapes.iter()).flat_map(|s| s.lines.iter()).map(|l| l.text.clone()).collect()
}
fn ok_with(e: &Entries, want_slides: usize, want_text: &[&str]) -> Deck {
    let d = open(e).unwrap();
    assert_eq!(d.slides.len(), want_slides);
    let t = texts(&d);
    for w in want_text {
        assert!(t.iter().any(|x| x.contains(w)), "{w} missing from {t:?}");
    }
    d
}

#[test]
fn the_base_file_opens_whole() {
    let d = ok_with(&base(), 5, &["Title ONE", "Level two", "Rounded", "G2", "Link here", "Last slide"]);
    assert_eq!(d.slides[0].notes, "Notes for slide one");
}

/// Relationship targets as other producers write them ("./x", "../ppt/x", "\", other case, "%20"): the slide and
/// its notes were lost before.
#[test]
fn slide_targets_in_other_spellings_are_found() {
    for target in ["./slides/slide1.xml", "../ppt/slides/slide1.xml", "slides\\slide1.xml", "Slides/Slide1.xml", "/ppt/slides/slide1.xml"] {
        let mut e = base();
        edit(&mut e, PRES_RELS, "Target=\"slides/slide1.xml\"", &format!("Target=\"{target}\""));
        let d = ok_with(&e, 5, &["Title ONE"]);
        assert_eq!(d.slides[0].notes, "Notes for slide one", "{target}");
    }
    let mut e = base();
    rename(&mut e, S1, "ppt/slides/slide 1.xml");
    rename(&mut e, "ppt/slides/_rels/slide1.xml.rels", "ppt/slides/_rels/slide 1.xml.rels");
    edit(&mut e, PRES_RELS, "Target=\"slides/slide1.xml\"", "Target=\"slides/slide%201.xml\"");
    ok_with(&e, 5, &["Title ONE"]);
}

/// No list of slides, an empty one, or no presentation relationships: the slide parts are shown in order (before:
/// "This presentation has no slides" or "Broken .pptx").
#[test]
fn slides_are_found_without_the_slide_list() {
    let mut a = base();
    let p = get(&a, PRES);
    let (i, j) = (p.find("<p:sldIdLst>").unwrap(), p.find("</p:sldIdLst>").unwrap() + "</p:sldIdLst>".len());
    put(&mut a, PRES, format!("{}{}", &p[..i], &p[j..]));
    let mut b = base();
    put(&mut b, PRES, format!("{}<p:sldIdLst/>{}", &p[..i], &p[j..]));
    let mut c = base();
    drop_part(&mut c, PRES_RELS);
    let mut d = base();
    drop_part(&mut d, PRES);
    for e in [a, b, c, d] {
        let deck = ok_with(&e, 5, &["Title ONE", "Last slide"]);
        assert_eq!(texts(&deck).last().unwrap(), "Last slide", "slides in number order");
    }
}

/// A slide listed twice is shown once (deleting one copy deleted the part of the other, and the save was broken).
#[test]
fn a_slide_listed_twice_is_shown_once() {
    let mut e = base();
    edit(&mut e, PRES, "</p:sldIdLst>", "<p:sldId id=\"999\" r:id=\"rId7\"/></p:sldIdLst>");
    ok_with(&e, 5, &["Title ONE"]);
}

/// A slide cut short keeps the shapes before the cut; a slide with a bad character keeps all its text.
#[test]
fn damaged_slide_xml_keeps_what_can_be_read() {
    let mut e = base();
    let s = get(&e, S3);
    put(&mut e, S3, s[..s.find("G2").unwrap()].to_string());
    ok_with(&e, 5, &["Rounded", "Arrow", "Last slide"]);
    let mut e = base();
    edit(&mut e, S1, "Title ONE", "a&#x1;b&#xD800;c");
    ok_with(&e, 5, &["a\u{FFFD}b\u{FFFD}c"]);
}

/// 200,000 nested elements and 3,000 nested groups overflowed the stack and stopped the app.
#[test]
fn deeply_nested_slides_open() {
    let mut e = base();
    let n = 200_000;
    edit(&mut e, S3, "</p:spTree>", &format!("{}{}</p:spTree>", "<a:x>".repeat(n), "</a:x>".repeat(n)));
    ok_with(&e, 5, &["Rounded"]);
    let mut e = base();
    let g = |i: usize| format!("<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"9{i}\" name=\"g\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"100\" cy=\"100\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"100\" cy=\"100\"/></a:xfrm></p:grpSpPr>");
    let deep: String = (0..3000).map(g).collect();
    edit(&mut e, S3, "</p:spTree>", &format!("{deep}{}</p:spTree>", "</p:grpSp>".repeat(3000)));
    ok_with(&e, 5, &["Rounded"]);
}

/// Slide sizes that cannot be real gave infinite or zero shape boxes.
#[test]
fn impossible_slide_sizes_get_the_standard_size() {
    for size in ["cx=\"0\" cy=\"0\"", "cx=\"-9144000\" cy=\"-6858000\"", "cx=\"99999999999999\" cy=\"1\"", "cx=\"wide\" cy=\"tall\"", "cx=\"NaN\" cy=\"inf\"", "cx=\"1\" cy=\"1\""] {
        let mut e = base();
        edit(&mut e, PRES, "cx=\"12191695\" cy=\"6858000\"", size);
        let d = ok_with(&e, 5, &["Title ONE"]);
        assert_eq!((d.w_pt.round(), d.h_pt.round()), (960.0, 540.0), "{size}");
    }
    // A real but unusual size stays: a 56 x 1 inch banner.
    let mut e = base();
    edit(&mut e, PRES, "cx=\"12191695\" cy=\"6858000\"", "cx=\"51206400\" cy=\"914400\"");
    assert_eq!(open(&e).unwrap().w_pt.round(), 4032.0);
}

/// Numbers from a damaged or crafted slide: each one is made drawable.
#[test]
fn nonsense_numbers_in_a_slide_are_made_drawable() {
    let cases: Vec<(&str, &str, &str)> = vec![
        (S1, "<a:r><a:t>Title ONE", "<a:r><a:rPr sz=\"0\"/><a:t>Title ONE"),
        (S1, "<a:r><a:t>Title ONE", "<a:r><a:rPr sz=\"-1200\"/><a:t>Title ONE"),
        (S1, "<a:r><a:t>Title ONE", "<a:r><a:rPr sz=\"99999999\"/><a:t>Title ONE"),
        ("ppt/slides/slide2.xml", "<a:bodyPr/>", "<a:bodyPr><a:normAutofit fontScale=\"0\" lnSpcReduction=\"100000\"/></a:bodyPr>"),
        ("ppt/slides/slide2.xml", "<a:bodyPr/>", "<a:bodyPr><a:normAutofit fontScale=\"-50000\"/></a:bodyPr>"),
        ("ppt/slides/slide2.xml", "<a:pPr lvl=\"1\"/>", "<a:pPr lvl=\"99\"><a:lnSpc><a:spcPct val=\"99999999\"/></a:lnSpc></a:pPr>"),
        (S3, "rot=\"1800000\"", "rot=\"99999999999999999\""),
        (S3, "<a:off x=\"914400\" y=\"914400\"/><a:ext cx=\"2743200\" cy=\"1828800\"/>", "<a:off x=\"9223372036854775807\" y=\"-9223372036854775808\"/><a:ext cx=\"9223372036854775807\" cy=\"-5\"/>"),
        (S3, "<a:off x=\"914400\" y=\"914400\"/>", "<a:off x=\"abc\" y=\"NaN\"/>"),
        (S3, "</a:prstGeom>", "</a:prstGeom><a:ln w=\"-99999999999\"/>"),
        (S4, "<a:stretch>", "<a:srcRect l=\"100000\" r=\"100000\" t=\"100000\" b=\"100000\"/><a:stretch>"),
        (S4, "<a:stretch>", "<a:srcRect l=\"60000\" r=\"60000\" t=\"-500000\" b=\"abc\"/><a:stretch>"),
    ];
    for (part, from, to) in cases {
        let mut e = base();
        edit(&mut e, part, from, to);
        let d = open(&e).unwrap_or_else(|err| panic!("{to}: {err}"));
        assert_eq!(d.slides.len(), 5);
    }
}

#[test]
fn tables_and_charts_with_holes_are_made_drawable() {
    // A row with a cell less than the others.
    let mut e = base();
    let s = get(&e, S4);
    let (i, j) = (s.find("<a:tc>").unwrap(), s.find("</a:tc>").unwrap() + "</a:tc>".len());
    put(&mut e, S4, format!("{}{}", &s[..i], &s[j..]));
    let d = ok_with(&e, 5, &[]);
    let t = d.slides[3].shapes.iter().find_map(|s| s.table.clone()).unwrap();
    assert!(t.iter().all(|r| r.len() == 3));
    // Values that are not numbers.
    let mut e = base();
    let c = "ppt/charts/chart1.xml";
    let s = get(&e, c).replacen("<c:v>1</c:v>", "<c:v>NaN</c:v>", 1).replacen("<c:v>2</c:v>", "<c:v>1e400</c:v>", 1);
    put(&mut e, c, s);
    ok_with(&e, 5, &[]);
}

/// A slide with 30,000 shapes took minutes (a search per shape); it must open in seconds.
#[test]
fn a_slide_with_many_shapes_opens_quickly() {
    let mut e = base();
    let sp: String = (0..30_000)
        .map(|i| format!("<p:sp><p:nvSpPr><p:cNvPr id=\"{}\" name=\"s\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"{}\" y=\"0\"/><a:ext cx=\"1000\" cy=\"1000\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr/><a:p><a:r><a:t>x</a:t></a:r></a:p></p:txBody></p:sp>", 1000 + i, i * 100))
        .collect();
    edit(&mut e, S3, "</p:spTree>", &format!("{sp}</p:spTree>"));
    let t = Instant::now();
    let bytes = write_entries(&e, false);
    let mut doc = PptxDoc::from_bytes(&bytes).unwrap();
    let d = doc.deck();
    assert!(d.slides[2].shapes.len() > 30_000);
    // Debug builds are slow; the phone runs a release build, about ten times faster.
    assert!(t.elapsed() < Duration::from_secs(if cfg!(debug_assertions) { 60 } else { 5 }), "{:?}", t.elapsed());
}

/// A package that is not a presentation, or is empty, gives an error and no panic.
#[test]
fn not_a_presentation_is_an_error() {
    for bytes in [Vec::new(), b"<html><body>no</body></html>".to_vec(), vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0, 0]] {
        assert!(PptxDoc::from_bytes(&bytes).is_err());
    }
    let mut e = base();
    e.retain(|(n, _)| !n.starts_with("ppt/"));
    assert!(PptxDoc::from_bytes(&write_entries(&e, false)).is_err());
}

// ---- .odp (fixtures/slides/base.odp: LibreOffice's conversion of base.pptx)

use documents_core::slides::odp::OdpDoc;

fn base_odp() -> Entries {
    let b = std::fs::read(format!("{}/tests/fixtures/slides/base.odp", env!("CARGO_MANIFEST_DIR"))).unwrap();
    read_entries(&b).unwrap()
}
fn open_odp(e: &Entries) -> Result<Deck, String> {
    let bytes = write_entries(e, true);
    let mut doc = OdpDoc::from_bytes(&bytes)?;
    let d = doc.deck();
    drawable(&d)?;
    let mut again = OdpDoc::from_bytes(&doc.write()).map_err(|e| format!("the saved file does not open: {e}"))?;
    assert_eq!(again.deck().slides.len(), d.slides.len());
    Ok(d)
}

/// Page sizes that cannot be real (one of them was enough to give a 2,834,650,000 pt wide slide).
#[test]
fn odp_impossible_page_sizes_get_the_default_size() {
    for size in ["fo:page-width=\"0cm\" fo:page-height=\"0cm\"", "fo:page-width=\"99999999cm\" fo:page-height=\"19.05cm\"", "fo:page-width=\"wide\" fo:page-height=\"tall\"", ""] {
        let mut e = base_odp();
        edit(&mut e, "styles.xml", "fo:page-width=\"33.866cm\" fo:page-height=\"19.05cm\"", size);
        let d = open_odp(&e).unwrap();
        assert_eq!((d.w_pt, d.h_pt), (794.0, 446.0), "{size}");
        assert_eq!(d.slides.len(), 5);
    }
}

/// content.xml cut short keeps the pages before the cut (before: "XML error").
#[test]
fn odp_cut_content_keeps_the_first_pages() {
    let mut e = base_odp();
    let c = get(&e, "content.xml");
    put(&mut e, "content.xml", c[..c.find("Last slide").unwrap() - 200].to_string());
    let d = open_odp(&e).unwrap();
    assert_eq!(d.slides.len(), 4);
    assert!(texts(&d).iter().any(|t| t == "G2"));
}

/// A file saved with a password says so (before: "cannot decode input using UTF-8").
#[test]
fn odp_with_a_password_says_so() {
    let mut e = base_odp();
    edit(&mut e, "META-INF/manifest.xml", "manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/>", "manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"><manifest:encryption-data manifest:checksum-type=\"SHA1/1K\" manifest:checksum=\"x\"/></manifest:file-entry>");
    put(&mut e, "content.xml", vec![0x9Fu8; 4000]);
    let err = OdpDoc::from_bytes(&write_entries(&e, true)).err().unwrap();
    assert!(err.contains("password"), "{err}");
}

// ---- the parts of a package for the app (model::package_entries)

use documents_core::slides::model::{package_entries, PASSWORD_MESSAGE};

/// The app's zip reader fails on these; the core reads them for it.
#[test]
fn damaged_zips_give_their_parts() {
    let raw = std::fs::read(format!("{}/tests/fixtures/slides/base.pptx", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let truncated = &raw[..raw.len() * 2 / 3];
    let cd = raw.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    for bytes in [truncated, &raw[..cd]] {
        let e = package_entries(bytes).unwrap();
        assert!(e.iter().any(|(n, _)| n == "ppt/presentation.xml"));
        assert!(PptxDoc::try_new(e).is_ok());
    }
}

/// A password-protected PowerPoint file is an OLE container with an encrypted package: it says so.
#[test]
fn password_protected_pptx_says_so() {
    let mut b = std::fs::read(format!("{}/tests/fixtures/corpus/launch.ppt", env!("CARGO_MANIFEST_DIR"))).unwrap();
    assert_eq!(package_entries(&b).unwrap_err(), "Not a .pptx file");
    // The stream's name in the OLE directory, as an encrypted file has it.
    let name: Vec<u8> = "PowerPoint Document".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let at = b.windows(name.len()).position(|w| w == name.as_slice()).unwrap();
    let new: Vec<u8> = "EncryptedPackage\0".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    b[at..at + 64].fill(0);
    b[at..at + new.len()].copy_from_slice(&new);
    b[at + 64..at + 66].copy_from_slice(&(new.len() as u16).to_le_bytes());
    assert_eq!(package_entries(&b).unwrap_err(), documents_core::office_crypto::PASSWORD_NEEDED);
}

/// A picture that cannot be drawn (damaged, missing, EMF) left nothing on the slide; now a grey box at its place.
#[test]
fn undrawable_pictures_leave_a_grey_box() {
    use documents_core::slides::pptx::PICTURE_GAP_FILL;
    let emf = [vec![1u8, 0, 0, 0], vec![0; 36], b" EMF".to_vec(), vec![0; 60]].concat();
    for bytes in [b"\x89PNG\r\n\x1a\ngarbage".to_vec(), Vec::new(), emf] {
        let mut e = base();
        put(&mut e, "ppt/media/image1.png", bytes);
        let d = open(&e).unwrap();
        let s4 = &d.slides[3].shapes;
        assert!(s4.iter().all(|s| s.image.is_none()));
        let gap = s4.iter().find(|s| s.fill == Some(PICTURE_GAP_FILL)).expect("a grey box");
        assert!(gap.w > 0.2 && gap.h > 0.2);
    }
    let mut e = base_odp();
    let pic = e.iter().find(|(n, _)| n.starts_with("Pictures/") && n.ends_with(".png")).unwrap().0.clone();
    put(&mut e, &pic, b"\x89PNG\r\n\x1a\ngarbage".to_vec());
    let d = open_odp(&e).unwrap();
    assert!(d.slides[3].shapes.iter().any(|s| s.fill == Some(PICTURE_GAP_FILL)));
}

/// An old .ppt saved with a password: its slides are encrypted bytes. It says so (before: "Not a PowerPoint
/// presentation", or random text from the encrypted bytes).
#[test]
fn password_protected_ppt_says_so() {
    let b = std::fs::read(format!("{}/tests/fixtures/corpus/launch.ppt", env!("CARGO_MANIFEST_DIR"))).unwrap();
    assert!(documents_core::legacy::read_ppt(&b).is_ok());
    // The Current User atom's header token, as an encrypted file has it.
    let plain = 0xE391_C05Fu32.to_le_bytes();
    let at = b.windows(4).position(|w| w == plain).expect("token");
    let mut enc = b.clone();
    enc[at..at + 4].copy_from_slice(&0xF3D1_C4DFu32.to_le_bytes());
    assert_eq!(documents_core::legacy::read_ppt(&enc).unwrap_err(), PASSWORD_MESSAGE);
    assert_eq!(documents_core::legacy::read_ppt_outline(&enc).unwrap_err(), PASSWORD_MESSAGE);
}

/// EMF and WMF pictures (written by LibreOffice from a 120 x 80 PNG) were grey boxes; their bitmap is now drawn.
#[test]
fn emf_and_wmf_pictures_show_their_bitmap() {
    for name in ["pic.emf", "pic.wmf"] {
        let pic = std::fs::read(format!("{}/tests/fixtures/slides/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let mut e = base();
        put(&mut e, "ppt/media/image1.png", pic);
        let d = open(&e).unwrap();
        let img = d.slides[3].shapes.iter().find_map(|s| s.image.clone()).expect(name);
        assert_eq!((img.width, img.height), (120, 80), "{name}");
    }
}

/// Strict OOXML measures with units, other namespace prefixes and a default namespace: the shapes are read (before:
/// dropped, and the whole first slide was empty).
#[test]
fn strict_measures_and_other_prefixes_are_read() {
    let mut e = base();
    edit(&mut e, S3, "<a:off x=\"914400\" y=\"914400\"/><a:ext cx=\"2743200\" cy=\"1828800\"/>", "<a:off x=\"1in\" y=\"2.54cm\"/><a:ext cx=\"3in\" cy=\"2in\"/>");
    let d = ok_with(&e, 5, &["Rounded"]);
    let r = d.slides[2].shapes.iter().find(|s| s.lines.iter().any(|l| l.text == "Rounded")).unwrap();
    assert!((r.w * 13.333 - 3.0).abs() < 0.05, "3 inches wide: {}", r.w);
    for (from, to) in [("p:", "pml:"), ("p:", "")] {
        let mut e = base();
        let s = get(&e, S1).replace(&format!("<{from}"), &format!("<{to}")).replace(&format!("</{from}"), &format!("</{to}"));
        let s = if to.is_empty() { s.replace("xmlns:p=", "xmlns=") } else { s.replace("xmlns:p=", "xmlns:pml=") };
        put(&mut e, S1, s);
        ok_with(&e, 5, &["Title ONE", "Subtitle text"]);
    }
}

/// A bad autofit scale (0, negative) left every line at the 18 pt fallback; the text now keeps its own size.
#[test]
fn a_bad_autofit_scale_keeps_the_text_size() {
    let good = open(&base()).unwrap();
    let size = |d: &Deck| d.slides[1].shapes.iter().flat_map(|s| s.lines.iter()).find(|l| l.text == "Level zero").unwrap().size_pt;
    // The body text's own bodyPr (the last one before "Level zero").
    let with_scale = |scale: &str| {
        let mut e = base();
        let s = get(&e, "ppt/slides/slide2.xml");
        let at = s[..s.find("Level zero").unwrap()].rfind("<a:bodyPr/>").unwrap();
        put(&mut e, "ppt/slides/slide2.xml", format!("{}<a:bodyPr><a:normAutofit fontScale=\"{scale}\"/></a:bodyPr>{}", &s[..at], &s[at + 11..]));
        e
    };
    for scale in ["0", "-50000", "abc"] {
        let e = with_scale(scale);
        assert_eq!(size(&open(&e).unwrap()), size(&good), "{scale}");
    }
    // A real scale still shrinks, also written as a Strict percentage.
    for scale in ["50000", "50%"] {
        let e = with_scale(scale);
        assert!((size(&open(&e).unwrap()) - size(&good) / 2.0).abs() < 0.6, "{scale}");
    }
}

/// A file with no [Content_Types].xml or _rels/.rels opened, but its save did not open in PowerPoint; a save adds them.
#[test]
fn a_save_adds_the_missing_package_lists() {
    let mut e = base();
    drop_part(&mut e, "[Content_Types].xml");
    drop_part(&mut e, "_rels/.rels");
    let mut doc = PptxDoc::from_bytes(&write_entries(&e, false)).unwrap();
    let saved = read_entries(&doc.write()).unwrap();
    let ct = get(&saved, "[Content_Types].xml");
    assert!(ct.contains("/ppt/presentation.xml") && ct.contains("/ppt/slides/slide1.xml") && ct.contains("Extension=\"png\""));
    assert!(get(&saved, "_rels/.rels").contains("ppt/presentation.xml"));
    // A list that exists is kept as it is.
    let mut doc = PptxDoc::from_bytes(&write_entries(&base(), false)).unwrap();
    assert_eq!(get(&read_entries(&doc.write()).unwrap(), "[Content_Types].xml"), get(&base(), "[Content_Types].xml"));
}

/// A zip with the same part twice, the later copy broken: the readable copy is kept (before: the slide was lost).
#[test]
fn a_duplicate_part_keeps_the_readable_copy() {
    let raw = std::fs::read(format!("{}/tests/fixtures/slides/base.pptx", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let src = read_entries(&raw).unwrap();
    for (n, b) in &src {
        z.start_file(n.as_str(), zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut z, b).unwrap();
    }
    let bytes = z.finish().unwrap().into_inner();
    // The zip writer refuses a second part with the same name, so the second copy is added by hand: a local header,
    // its data, and one more record in the list of parts.
    let bytes = add_duplicate(&bytes, S1, b"<broken");
    let e = read_entries(&bytes).unwrap();
    assert!(get(&e, S1).contains("Title ONE"));
}

/// `zip` with one more stored part named `name` (a name that it already holds), as a damaged zip has it.
fn add_duplicate(zip: &[u8], name: &str, data: &[u8]) -> Vec<u8> {
    let eocd = zip.windows(4).rposition(|w| w == b"PK\x05\x06").unwrap();
    let cd_at = u32::from_le_bytes(zip[eocd + 16..eocd + 20].try_into().unwrap()) as usize;
    let cd_len = u32::from_le_bytes(zip[eocd + 12..eocd + 16].try_into().unwrap()) as usize;
    let count = u16::from_le_bytes(zip[eocd + 10..eocd + 12].try_into().unwrap());
    let crc = {
        // CRC-32 (IEEE), bit by bit.
        let mut c = 0xFFFF_FFFFu32;
        for &b in data {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
            }
        }
        !c
    };
    let n = name.as_bytes();
    let mut local = Vec::new();
    local.extend_from_slice(b"PK\x03\x04\x14\x00\x00\x00\x00\x00\x00\x00\x00\x00");
    local.extend_from_slice(&crc.to_le_bytes());
    local.extend_from_slice(&(data.len() as u32).to_le_bytes());
    local.extend_from_slice(&(data.len() as u32).to_le_bytes());
    local.extend_from_slice(&(n.len() as u16).to_le_bytes());
    local.extend_from_slice(&0u16.to_le_bytes());
    local.extend_from_slice(n);
    local.extend_from_slice(data);
    let mut central = Vec::new();
    central.extend_from_slice(b"PK\x01\x02\x14\x00\x14\x00\x00\x00\x00\x00\x00\x00\x00\x00");
    central.extend_from_slice(&crc.to_le_bytes());
    central.extend_from_slice(&(data.len() as u32).to_le_bytes());
    central.extend_from_slice(&(data.len() as u32).to_le_bytes());
    central.extend_from_slice(&(n.len() as u16).to_le_bytes());
    central.extend_from_slice(&[0; 12]);
    central.extend_from_slice(&(cd_at as u32).to_le_bytes());
    central.extend_from_slice(n);
    let mut out = zip[..cd_at].to_vec();
    out.extend_from_slice(&local);
    let new_cd = out.len();
    out.extend_from_slice(&zip[cd_at..cd_at + cd_len]);
    out.extend_from_slice(&central);
    let mut end = zip[eocd..eocd + 22].to_vec();
    end[8..10].copy_from_slice(&(count + 1).to_le_bytes());
    end[10..12].copy_from_slice(&(count + 1).to_le_bytes());
    end[12..16].copy_from_slice(&((cd_len + central.len()) as u32).to_le_bytes());
    end[16..20].copy_from_slice(&(new_cd as u32).to_le_bytes());
    out.extend_from_slice(&end);
    out
}
