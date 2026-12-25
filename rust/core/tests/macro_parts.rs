//! Macros of an Office file through a save. The files are made here; the "projects" in them are not real code.

use documents_core::file::{open_bytes, prepare, Content};
use documents_core::platform_logic::zip_read;
use std::io::Write;

const CT: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const PR: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const OR: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const VBA: &str = "http://schemas.microsoft.com/office/2006/relationships";

fn zipped(parts: &[(&str, String)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, t) in parts {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn part(file: &[u8], name: &str) -> Option<String> {
    zip_read(file).unwrap().into_iter().find(|(n, _)| n == name).map(|(_, b)| String::from_utf8_lossy(&b).into_owned())
}

fn root_rels(main: &str) -> String {
    format!(r#"<Relationships xmlns="{PR}"><Relationship Id="r1" Type="{OR}/officeDocument" Target="{main}"/><Relationship Id="r2" Type="{VBA}/ui/extensibility" Target="customUI/customUI.xml"/></Relationships>"#)
}

fn workbook() -> Vec<u8> {
    zipped(&[
        ("[Content_Types].xml", format!(r#"<Types xmlns="{CT}"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="bin" ContentType="application/vnd.ms-office.vbaProject"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.ms-excel.sheet.macroEnabled.main+xml"/><Override PartName="/xl/sign.bin" ContentType="application/vnd.ms-office.vbaProjectSignature"/></Types>"#)),
        ("_rels/.rels", root_rels("xl/workbook.xml")),
        ("customUI/customUI.xml", "<customUI><button id=\"b\" onAction=\"Go\"/></customUI>".into()),
        ("xl/workbook.xml", format!(r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="{OR}"><workbookPr codeName="ThisWorkbook"/><sheets><sheet name="Costs" sheetId="1" r:id="r1"/><sheet name="Lists" sheetId="2" state="veryHidden" r:id="r2"/></sheets></workbook>"#)),
        ("xl/_rels/workbook.xml.rels", format!(r#"<Relationships xmlns="{PR}"><Relationship Id="r1" Type="{OR}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="r2" Type="{OR}/worksheet" Target="worksheets/sheet2.xml"/><Relationship Id="r3" Type="{VBA}/vbaProject" Target="vbaProject.bin"/></Relationships>"#)),
        ("xl/_rels/vbaProject.bin.rels", format!(r#"<Relationships xmlns="{PR}"><Relationship Id="r1" Type="{VBA}/vbaProjectSignature" Target="sign.bin"/></Relationships>"#)),
        ("xl/vbaProject.bin", "project".into()),
        ("xl/sign.bin", "signature".into()),
        ("xl/worksheets/sheet1.xml", r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetPr codeName="Sheet1"/><sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData></worksheet>"#.into()),
        ("xl/worksheets/sheet2.xml", r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetPr codeName="Sheet2"><tabColor rgb="FFFF0000"/></sheetPr><sheetData/></worksheet>"#.into()),
    ])
}

fn document() -> Vec<u8> {
    let w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    zipped(&[
        ("[Content_Types].xml", format!(r#"<Types xmlns="{CT}"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="bin" ContentType="application/vnd.ms-office.vbaProject"/><Override PartName="/word/document.xml" ContentType="application/vnd.ms-word.document.macroEnabled.main+xml"/><Override PartName="/word/vbaData.xml" ContentType="application/vnd.ms-word.vbaData+xml"/></Types>"#)),
        ("_rels/.rels", root_rels("word/document.xml")),
        ("customUI/customUI.xml", "<customUI/>".into()),
        ("word/document.xml", format!(r#"<w:document xmlns:w="{w}"><w:body><w:p><w:r><w:t>Hello</w:t></w:r></w:p></w:body></w:document>"#)),
        ("word/_rels/document.xml.rels", format!(r#"<Relationships xmlns="{PR}"><Relationship Id="r1" Type="{VBA}/vbaProject" Target="vbaProject.bin"/><Relationship Id="r2" Type="{VBA}/keyMapCustomizations" Target="customizations.xml"/></Relationships>"#)),
        ("word/_rels/vbaProject.bin.rels", format!(r#"<Relationships xmlns="{PR}"><Relationship Id="r1" Type="{VBA}/wordVbaData" Target="vbaData.xml"/></Relationships>"#)),
        ("word/vbaProject.bin", "project".into()),
        ("word/vbaData.xml", "<wne:vbaSuppData xmlns:wne=\"x\"/>".into()),
        ("word/customizations.xml", "<wne:tcg xmlns:wne=\"x\"/>".into()),
    ])
}

#[test]
fn a_workbook_with_macros_keeps_them_in_its_own_format_only() {
    let (mut c, origin) = open_bytes("costs.xlsm", workbook(), None).unwrap();
    assert_eq!((origin.format.as_str(), origin.as_copy), ("xlsm", false));
    let Content::Sheet(wb) = &mut c else { panic!() };
    assert!(wb.rename_sheet(0, "Prices"));
    wb.duplicate_sheet(0);
    let out = prepare(&mut c, &origin, "costs.xlsm").unwrap();
    assert!(out.losses.is_empty(), "{:?}", out.losses);
    let f = &out.bytes;
    assert_eq!(part(f, "xl/vbaProject.bin").as_deref(), Some("project"));
    assert_eq!(part(f, "xl/sign.bin").as_deref(), Some("signature"));
    assert!(part(f, "customUI/customUI.xml").is_some() && part(f, "_rels/.rels").unwrap().contains("customUI/customUI.xml"));
    let types = part(f, "[Content_Types].xml").unwrap();
    assert!(types.contains("sheet.macroEnabled.main+xml") && !types.contains("spreadsheetml.sheet.main+xml"), "{types}");
    assert!(types.contains(r#"PartName="/xl/sign.bin" ContentType="application/vnd.ms-office.vbaProjectSignature""#), "{types}");
    assert!(types.contains(r#"PartName="/xl/vbaProject.bin" ContentType="application/vnd.ms-office.vbaProject""#), "{types}");
    // The macros know a sheet by its code name, whatever the user calls it. A copy of the sheet has none.
    let book = part(f, "xl/workbook.xml").unwrap();
    assert!(book.contains(r#"<workbookPr codeName="ThisWorkbook"/><sheets>"#) && book.contains(r#"state="veryHidden""#), "{book}");
    assert!(part(f, "xl/worksheets/sheet1.xml").unwrap().contains(r#"codeName="Sheet1""#));
    assert!(!part(f, "xl/worksheets/sheet2.xml").unwrap().contains("codeName"));
    assert!(part(f, "xl/worksheets/sheet3.xml").unwrap().contains(r#"codeName="Sheet2""#));
    // .xlsx cannot hold macros: the file has none, and the save says so.
    let plain = prepare(&mut c, &origin, "costs.xlsx").unwrap();
    assert!(plain.losses.iter().any(|l| l.id == "macros"));
    assert!(part(&plain.bytes, "xl/vbaProject.bin").is_none() && !part(&plain.bytes, "[Content_Types].xml").unwrap().contains("macroEnabled"));
}

#[test]
fn a_document_with_macros_keeps_them() {
    let (mut c, origin) = open_bytes("letter.docm", document(), None).unwrap();
    let out = prepare(&mut c, &origin, "letter.docm").unwrap();
    assert!(out.losses.is_empty(), "{:?}", out.losses);
    for name in ["word/vbaProject.bin", "word/vbaData.xml", "word/customizations.xml", "customUI/customUI.xml", "word/_rels/vbaProject.bin.rels"] {
        assert!(part(&out.bytes, name).is_some(), "{name}");
    }
    assert!(part(&out.bytes, "[Content_Types].xml").unwrap().contains("ms-word.document.macroEnabled.main+xml"));
    let rels = part(&out.bytes, "word/_rels/document.xml.rels").unwrap();
    assert!(rels.contains("/vbaProject\" Target=\"vbaProject.bin\"") && rels.contains("keyMapCustomizations"), "{rels}");
    // Again, from the saved file.
    let (mut c, origin) = open_bytes("letter.docm", out.bytes, None).unwrap();
    assert_eq!(part(&prepare(&mut c, &origin, "letter.docm").unwrap().bytes, "word/vbaProject.bin").as_deref(), Some("project"));
}

#[test]
fn a_new_file_with_a_macro_name_has_the_type_of_that_name() {
    for (name, want) in [("a.docm", "ms-word.document.macroEnabled"), ("a.xlsm", "ms-excel.sheet.macroEnabled"), ("a.pptm", "ms-powerpoint.presentation.macroEnabled")] {
        let mut c = match name {
            "a.docm" => Content::Word(Box::new(documents_core::file::word::template("blank"))),
            "a.xlsm" => Content::Sheet(documents_core::file::workbook::Workbook::from_sheets(Vec::new())),
            _ => Content::Slides(documents_core::file::deck::DeckFile::template("blank").unwrap()),
        };
        let out = prepare(&mut c, &documents_core::file::Origin::new_file("docx"), name).unwrap();
        assert!(part(&out.bytes, "[Content_Types].xml").unwrap().contains(want), "{name}");
        assert!(open_bytes(name, out.bytes, None).is_ok());
    }
}
