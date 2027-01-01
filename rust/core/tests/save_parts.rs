//! Parts of a file that the model does not hold stay at a save, and what goes away is told.

use documents_core::save_loss::report;
use documents_core::{doc, xlsx};
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

fn zip(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (n, b) in parts {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn parts(b: &[u8]) -> BTreeMap<String, String> {
    let mut z = zip::ZipArchive::new(Cursor::new(b)).unwrap();
    (0..z.len())
        .map(|i| {
            let mut f = z.by_index(i).unwrap();
            let mut v = Vec::new();
            f.read_to_end(&mut v).unwrap();
            (f.name().unwrap().to_string(), String::from_utf8_lossy(&v).into_owned())
        })
        .collect()
}

const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn rels(list: &[(&str, &str, &str)]) -> String {
    let l: String = list.iter().map(|(id, k, t)| format!("<Relationship Id=\"{id}\" Type=\"{}\" Target=\"{t}\"{}/>", if k.contains(':') { k.to_string() } else { format!("{REL}/{k}") }, if t.contains("://") { " TargetMode=\"External\"" } else { "" })).collect();
    format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{l}</Relationships>")
}

#[test]
fn the_settings_of_a_word_file_stay() {
    let w = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"";
    let file = zip(&[
        ("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/></Types>"),
        ("_rels/.rels", &rels(&[("a", "officeDocument", "word/document.xml"), ("b", "extended-properties", "docProps/app.xml")])),
        ("docProps/app.xml", "<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\"><Company>Virek &amp; Co</Company><Pages>7</Pages></Properties>"),
        ("word/document.xml", &format!("<w:document {w}><w:body><w:p><w:r><w:t>Hi</w:t></w:r></w:p></w:body></w:document>")),
        ("word/_rels/document.xml.rels", &rels(&[("a", "settings", "settings.xml"), ("b", "fontTable", "fontTable.xml"), ("c", "webSettings", "webSettings.xml")])),
        ("word/fontTable.xml", &format!("<w:fonts {w}><w:font w:name=\"Rare\"><w:altName w:val=\"Arial\"/></w:font></w:fonts>")),
        ("word/webSettings.xml", &format!("<w:webSettings {w}><w:optimizeForBrowser/></w:webSettings>")),
        ("word/settings.xml", &format!("<w:settings {w}><w:zoom w:percent=\"90\"/><w:attachedTemplate r:id=\"t\"/><w:stylePaneFormatFilter r:id=\"gone\"/><w:documentProtection w:edit=\"forms\" w:enforcement=\"1\"/><w:autoHyphenation/><w:footnotePr><w:footnote w:id=\"5\"/></w:footnotePr><w:compat><w:compatSetting w:name=\"compatibilityMode\" w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"12\"/></w:compat></w:settings>")),
        ("word/_rels/settings.xml.rels", &rels(&[("t", "attachedTemplate", "file:///C:/letter.dotx")])),
    ]);
    let d = doc::docx::read(&file, false, false).unwrap();
    let r = report("a.docx", &file, doc::docx::write(&d));
    assert_eq!(r.losses, vec![]);
    let p = parts(&r.bytes);
    let s = &p["word/settings.xml"];
    for want in ["w:percent=\"90\"", "w:edit=\"forms\"", "<w:autoHyphenation", "w:val=\"12\"", "r:id=\"t\""] {
        assert!(s.contains(want), "{want}: {s}");
    }
    assert!(!s.contains("gone") && !s.contains("w:val=\"15\"") && !s.contains("w:id=\"5\""));
    assert!(p["word/_rels/settings.xml.rels"].contains("letter.dotx"));
    assert!(p["docProps/app.xml"].contains("Virek &amp; Co") && !p["docProps/app.xml"].contains("Pages"));
    assert!(p["word/fontTable.xml"].contains("Rare") && p["word/webSettings.xml"].contains("optimizeForBrowser"));
    assert!(p["word/_rels/document.xml.rels"].contains("fontTable.xml"));
    assert!(doc::docx::read(&r.bytes, false, false).is_ok());
}

#[test]
fn a_picture_in_a_cell_stays() {
    let m = "xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"";
    let file = zip(&[
        ("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/></Types>"),
        ("_rels/.rels", &rels(&[("a", "officeDocument", "xl/workbook.xml")])),
        ("xl/workbook.xml", &format!("<workbook {m}><sheets><sheet name=\"A\" sheetId=\"1\" r:id=\"a\"/></sheets></workbook>")),
        ("xl/_rels/workbook.xml.rels", &rels(&[("a", "worksheet", "worksheets/sheet1.xml"), ("b", "sheetMetadata", "metadata.xml"), ("c", "http://schemas.microsoft.com/office/2022/10/relationships/richValueRel", "richData/richValueRel.xml")])),
        ("xl/metadata.xml", &format!("<metadata {m}><metadataTypes count=\"1\"><metadataType name=\"XLRICHVALUE\"/></metadataTypes><valueMetadata count=\"1\"><bk><rc t=\"1\" v=\"0\"/></bk></valueMetadata></metadata>")),
        ("xl/richData/richValueRel.xml", "<richValueRels xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><rel r:id=\"p\"/></richValueRels>"),
        ("xl/richData/_rels/richValueRel.xml.rels", &rels(&[("p", "image", "../media/image1.png")])),
        ("xl/media/image1.png", "PICTURE"),
        ("xl/worksheets/sheet1.xml", &format!("<worksheet {m}><sheetData><row r=\"1\"><c r=\"A1\" t=\"e\" vm=\"1\"><v>#VALUE!</v></c><c r=\"B1\" t=\"e\" vm=\"1\"><v>#VALUE!</v></c></row></sheetData></worksheet>")),
    ]);
    let mut wb = xlsx::read(&file).unwrap();
    wb.sheets[0].set(0, 1, "7");
    wb.sheets[0].set(2, 0, "=SEQUENCE(2)");
    let p = parts(&report("a.xlsx", &file, xlsx::write(&wb).unwrap()).bytes);
    let s = &p["xl/worksheets/sheet1.xml"];
    assert_eq!(s.matches(" vm=\"1\"").count(), 1, "{s}");
    assert!(s.contains(" cm=\"1\""));
    assert_eq!(p["xl/media/image1.png"], "PICTURE");
    let l = &p["xl/metadata.xml"];
    assert!(l.contains("XLRICHVALUE") && l.contains("XLDAPR") && l.contains("<rc t=\"2\" v=\"0\"") && l.find("cellMetadata") < l.find("valueMetadata"), "{l}");
    assert!(p["xl/_rels/workbook.xml.rels"].contains("richValueRel"));
}

/// A picture that only the platform can read has an empty paragraph before it in the model, for an app that cannot show it. A save
/// does not write it: a file had one more empty line after each save.
#[test]
fn a_save_writes_no_empty_line_before_a_picture() {
    let w = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"";
    let pic = |pr: &str| format!("<w:p>{pr}<w:r><w:drawing><wp:inline><wp:extent cx=\"127000\" cy=\"127000\"/><wp:docPr id=\"1\" name=\"p\"/><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic><pic:nvPicPr><pic:cNvPr id=\"1\" name=\"p\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"g\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:prstGeom prst=\"rect\"/></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>");
    let word = |s: &str| format!("<w:p><w:r><w:t>{s}</w:t></w:r></w:p>");
    let table = |s: &str| format!("<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"6000\"/></w:tblGrid><w:tr><w:tc><w:tcPr/>{s}</w:tc></w:tr></w:tbl>");
    let inner = table(&(pic("") + &word("deep")));
    let body = word("one") + &pic("<w:pPr><w:pageBreakBefore/></w:pPr>") + &word("two") + &table(&(word("a") + &pic("") + &word("b") + &inner + &word("c"))) + &word("end");
    let file = zip(&[
        ("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"gif\" ContentType=\"image/gif\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/></Types>"),
        ("_rels/.rels", &rels(&[("a", "officeDocument", "word/document.xml")])),
        ("word/_rels/document.xml.rels", &rels(&[("g", "image", "media/g.gif")])),
        ("word/media/g.gif", "GIF89a\n\0\n\0\0\0\0"),
        ("word/document.xml", &format!("<w:document {w}><w:body>{body}<w:sectPr/></w:body></w:document>")),
    ]);
    let lines = |x: &str| x.matches("<w:p>").count() + x.matches("<w:p ").count() + x.matches("<w:p/>").count();
    let d = doc::docx::read(&file, false, false).unwrap();
    assert!(d.paras[1].stand_in && d.paras[2].image.is_some());
    let x = parts(&doc::docx::write(&d))["word/document.xml"].clone();
    assert_eq!((lines(&x), x.matches("<w:drawing").count(), x.matches("pageBreakBefore").count()), (lines(&body), 3, 1), "{x}");
    let at = |s: &str| x.find(s).unwrap();
    assert!(at(">a<") < at(">b<") && at(">b<") < at(">deep<") && at(">deep<") < at(">c<"));
    // The same file saved as text of other kinds.
    let back = |d: doc::Doc| d.paras.iter().filter(|p| p.image.is_none() && p.table.is_none() && p.text().is_empty() && !p.stand_in).count();
    assert_eq!(back(doc::odt::read(&doc::odt::write(&d), false).unwrap()), 0);
    assert_eq!(back(doc::rtf::read(&doc::rtf::write(&d)).unwrap()), 0);
}
