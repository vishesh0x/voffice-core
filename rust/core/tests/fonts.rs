//! Fonts inside files: unpacked, named as the document names them, read from each kind of package and written back.
//! `josefin-sans-italic.fntdata` is Josefin Sans (SIL Open Font License 1.1) as Google Slides writes it into a .pptx.

use documents_core::doc::{Doc, DocFont, Looks, Para, Run};
use documents_core::file::{open_bytes, prepare, Content, Origin};
use documents_core::font_file;
use std::io::{Cursor, Write};

const PACKED: &[u8] = include_bytes!("fixtures/josefin-sans-italic.fntdata");

fn u16_at(b: &[u8], i: usize) -> u16 {
    u16::from_be_bytes([b[i], b[i + 1]])
}
fn u32_at(b: &[u8], i: usize) -> usize {
    u32::from_be_bytes(b[i..i + 4].try_into().unwrap()) as usize
}

fn table<'a>(font: &'a [u8], tag: &[u8; 4]) -> &'a [u8] {
    let n = usize::from(u16_at(font, 4));
    let r = (0..n).map(|i| &font[12 + 16 * i..28 + 16 * i]).find(|r| &r[..4] == tag).expect("table");
    &font[u32_at(r, 8)..u32_at(r, 8) + u32_at(r, 12)]
}

/// The family name in the font.
fn family(font: &[u8]) -> String {
    let t = table(font, b"name");
    let text = usize::from(u16_at(t, 4));
    let r = (0..usize::from(u16_at(t, 2))).map(|i| &t[6 + 12 * i..18 + 12 * i]).find(|r| u16_at(r, 6) == 1 && u16_at(r, 0) == 3).expect("name 1");
    let at = text + usize::from(u16_at(r, 10));
    let b = &t[at..at + usize::from(u16_at(r, 8))];
    String::from_utf16(&b.chunks(2).map(|c| u16_at(c, 0)).collect::<Vec<_>>()).unwrap()
}

fn package(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (n, b) in parts {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b).unwrap();
    }
    z.finish().unwrap().into_inner()
}

#[test]
fn a_packed_font_unpacks_whole() {
    let f = font_file::from_eot(PACKED).expect("a font");
    let glyphs = usize::from(u16_at(table(&f, b"maxp"), 4));
    assert_eq!(glyphs, 577);
    let (loca, glyf) = (table(&f, b"loca"), table(&f, b"glyf"));
    let long = table(&f, b"head")[51] == 1;
    let at = |i: usize| if long { u32_at(loca, 4 * i) } else { 2 * usize::from(u16_at(loca, 2 * i)) };
    assert_eq!(at(glyphs), glyf.len(), "the last glyph ends where the table ends");
    // Points and contours of all simple glyphs, counted in the font that a second program (libeot) made from this file.
    let (mut contours, mut points) = (0usize, 0usize);
    for i in 0..glyphs {
        let g = &glyf[at(i)..at(i + 1)];
        if g.len() > 10 && u16_at(g, 0) < 0x8000 {
            let c = usize::from(u16_at(g, 0));
            contours += c;
            points += usize::from(u16_at(g, 8 + 2 * c)) + 1;
        }
    }
    assert_eq!((contours, points), (395, 6282));
}

#[test]
fn a_damaged_packed_font_is_no_font_and_no_crash() {
    for n in (0..PACKED.len()).step_by(997) {
        let _ = font_file::from_eot(&PACKED[..n]);
        let mut b = PACKED.to_vec();
        b[n] ^= 0x5A;
        let _ = font_file::from_eot(&b);
    }
    assert!(font_file::from_eot(b"not a font").is_none());
}

#[test]
fn a_font_gets_the_name_that_the_document_uses() {
    let f = font_file::from_eot(PACKED).unwrap();
    let named = font_file::with_name(&f, "Käse Sans SemiBold", true, false);
    assert_eq!(family(&named), "Käse Sans SemiBold");
    assert_eq!(u16_at(table(&named, b"OS/2"), 4), 700);
    assert_eq!(table(&named, b"head")[45] & 3, 1, "bold, not italic");
    assert_eq!(table(&named, b"glyf"), table(&f, b"glyf"));
    assert_eq!(font_file::with_name(b"no font", "A", false, false), b"no font");
}

#[test]
fn a_presentation_gives_its_fonts() {
    let slide = documents_core::file::deck::DeckFile::template("blank").unwrap().snapshot();
    // The fonts of a file come from the list in presentation.xml and its relations.
    let b = package(&[
        ("ppt/presentation.xml", br#"<p:presentation xmlns:p="p" xmlns:r="r"><p:embeddedFontLst><p:embeddedFont><p:font typeface="Josefin Sans"/><p:italic r:id="rId7"/><p:bold r:id="rId9"/></p:embeddedFont></p:embeddedFontLst></p:presentation>"#),
        ("ppt/_rels/presentation.xml.rels", br#"<Relationships><Relationship Id="rId7" Target="fonts/font1.fntdata"/></Relationships>"#),
        ("ppt/fonts/font1.fntdata", PACKED),
    ]);
    let f = font_file::in_zip(&b);
    assert_eq!(f.len(), 1);
    assert_eq!((f[0].family.as_str(), f[0].bold, f[0].italic), ("Josefin Sans", false, true));
    assert!(font_file::is_font(&f[0].data));
    assert!(font_file::in_zip(&slide).is_empty());
}

#[test]
fn a_text_document_keeps_its_fonts_from_docx_to_odt_and_back() {
    let data = font_file::from_eot(PACKED).unwrap();
    let mut p = Para::default();
    p.runs.push(Run { text: "Words".into(), font: Some("Josefin Sans".into()), ..Default::default() });
    let mut doc = Doc::new(vec![p], Looks::default());
    doc.fonts = vec![DocFont { family: "Josefin Sans".into(), bold: false, italic: true, data }];
    let mut c = Content::Word(Box::new(doc.clone()));
    for ext in ["odt", "docx", "odt"] {
        let name = format!("a.{ext}");
        let b = prepare(&mut c, &Origin::new_file(ext), &name).unwrap().bytes;
        c = open_bytes(&name, b, None).unwrap().0;
        assert_eq!(c.fonts(), doc.fonts.as_slice(), "{ext}");
    }
}
