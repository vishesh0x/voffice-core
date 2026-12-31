//! A save over a Word file keeps what nobody changed exactly as the file had it.

use documents_core::doc::docx;
use documents_core::save_loss;
use std::io::{Cursor, Read, Write};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn package(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (n, t) in parts {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn part(file: &[u8], name: &str) -> String {
    let mut t = String::new();
    zip::ZipArchive::new(Cursor::new(file)).unwrap().by_name(name).unwrap().read_to_string(&mut t).unwrap();
    t
}

const HEAD: &str = r#"<w:p><w:r><w:t>Left</w:t></w:r><w:r><w:ptab w:relativeTo="margin" w:alignment="right" w:leader="none"/></w:r><w:hyperlink r:id="rId1"><w:r><w:t>Right</w:t></w:r></w:hyperlink></w:p>"#;

/// Paragraphs and a table with things that the model does not know.
const PARTS: [&str; 6] = [
    r#"<w:p w:rsidR="00AA11BB"><w:pPr><w:pStyle w:val="Fancy"/></w:pPr><w:proofErr w:type="spellStart"/><w:r w:rsidRPr="00CC22DD"><w:rPr><w:lang w:val="de-DE"/></w:rPr><w:t>Erster</w:t></w:r><w:proofErr w:type="spellEnd"/><w:r><w:t xml:space="preserve"> Satz</w:t></w:r></w:p>"#,
    r#"<w:p><w:smartTag w:uri="urn:x" w:element="place"><w:r><w:t>Indore</w:t></w:r></w:smartTag><w:bookmarkStart w:id="7" w:name="_GoBack"/><w:bookmarkEnd w:id="7"/></w:p>"#,
    r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="4"/></w:numPr></w:pPr><w:r><w:t>In a list</w:t></w:r></w:p>"#,
    r#"<w:p><w:hyperlink r:id="rId9" w:history="1"><w:r><w:rPr><w:rStyle w:val="Hyperlink"/></w:rPr><w:t>A link</w:t></w:r></w:hyperlink><w:r><w:lastRenderedPageBreak/><w:t xml:space="preserve"> and more</w:t></w:r></w:p>"#,
    r#"<w:tbl><w:tblPr><w:tblStyle w:val="Stripes"/><w:tblW w:w="0" w:type="auto"/><w:tblLook w:val="04A0"/></w:tblPr><w:tblGrid><w:gridCol w:w="4000"/><w:gridCol w:w="4000"/></w:tblGrid><w:tr w:rsidR="00EE33FF"><w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/></w:tcPr><w:p w:rsidR="00000001"><w:r><w:t>North</w:t></w:r></w:p></w:tc><w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/></w:tcPr><w:p w:rsidR="00000002"><w:r><w:t>South</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#,
    r#"<w:p w14:paraId="1A2B3C4D"><w:r><w:t>The last one</w:t></w:r></w:p>"#,
];

fn file() -> Vec<u8> {
    let rel = |l: &str| format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{l}</Relationships>"#);
    package(&[
        ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/header1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/><Override PartName="/word/header2.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/><Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/><Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/></Types>"#),
        ("_rels/.rels", &rel(&format!(r#"<Relationship Id="rId1" Type="{R}/officeDocument" Target="word/document.xml"/>"#))),
        ("word/_rels/document.xml.rels", &rel(&format!(r#"<Relationship Id="rId1" Type="{R}/styles" Target="styles.xml"/><Relationship Id="rId2" Type="{R}/numbering" Target="numbering.xml"/><Relationship Id="rId3" Type="{R}/settings" Target="settings.xml"/><Relationship Id="rId4" Type="{R}/header" Target="header1.xml"/><Relationship Id="rId5" Type="{R}/header" Target="header2.xml"/><Relationship Id="rId9" Type="{R}/hyperlink" Target="https://example.org/" TargetMode="External"/>"#))),
        ("word/styles.xml", &format!(r#"<w:styles xmlns:w="{W}"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Georgia" w:hAnsi="Georgia"/><w:sz w:val="21"/></w:rPr></w:rPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Standard"><w:name w:val="Normal"/><w:qFormat/></w:style><w:style w:type="paragraph" w:customStyle="1" w:styleId="Fancy"><w:name w:val="Fancy"/><w:basedOn w:val="Standard"/><w:rPr><w:caps/><w:color w:val="AA0000"/></w:rPr></w:style><w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:rPr><w:color w:val="0000FF"/><w:u w:val="single"/></w:rPr></w:style><w:style w:type="table" w:customStyle="1" w:styleId="Stripes"><w:name w:val="Stripes"/><w:tblPr><w:tblBorders><w:top w:val="single" w:sz="8" w:color="00AA00"/></w:tblBorders></w:tblPr></w:style><w:style w:type="paragraph" w:customStyle="1" w:styleId="Unused"><w:name w:val="Unused"/><w:pPr><w:numPr><w:numId w:val="4"/></w:numPr></w:pPr></w:style></w:styles>"#)),
        ("word/header1.xml", &format!(r#"<w:hdr xmlns:w="{W}" xmlns:r="{R}">{HEAD}</w:hdr>"#)),
        ("word/header2.xml", &format!(r#"<w:hdr xmlns:w="{W}"><w:p><w:r><w:t>Even pages</w:t></w:r></w:p></w:hdr>"#)),
        ("word/_rels/header1.xml.rels", &rel(&format!(r#"<Relationship Id="rId1" Type="{R}/hyperlink" Target="https://example.org/head" TargetMode="External"/>"#))),
        ("word/settings.xml", &format!(r#"<w:settings xmlns:w="{W}"><w:compat><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat></w:settings>"#)),
        ("word/numbering.xml", &format!(r#"<w:numbering xmlns:w="{W}"><w:abstractNum w:abstractNumId="3"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="upperRoman"/><w:lvlText w:val="%1)"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl></w:abstractNum><w:num w:numId="4"><w:abstractNumId w:val="3"/></w:num></w:numbering>"#)),
        ("word/document.xml", &format!(r#"<w:document xmlns:w="{W}" xmlns:r="{R}" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" mc:Ignorable="w14"><w:body>{}<w:sectPr><w:headerReference w:type="even" r:id="rId5"/><w:headerReference w:type="default" r:id="rId4"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr></w:body></w:document>"#, PARTS.concat())),
    ])
}

/// The file after a change, and its main part.
fn saved(original: &[u8], change: impl FnOnce(&mut documents_core::doc::Doc)) -> (Vec<u8>, String) {
    let mut d = docx::read_whole(original, false, true).unwrap();
    change(&mut d);
    let out = save_loss::report("a.docx", original, docx::write(&d)).bytes;
    let x = part(&out, "word/document.xml");
    (out, x)
}

/// A piece of XML without its numbers and links.
fn plain(x: &str) -> String {
    let mut x = x.to_string();
    for key in ["w:numId w:val=\"", "r:id=\"", "w:id=\""] {
        let mut from = 0;
        while let Some(p) = x[from..].find(key) {
            let a = from + p + key.len();
            let b = a + x[a..].find('"').unwrap();
            x.replace_range(a..b, "");
            from = a;
        }
    }
    x
}

#[test]
fn paragraphs_that_nobody_changed_stay_as_they_were() {
    let original = file();
    let (out, x) = saved(&original, |d| d.paras.last_mut().unwrap().runs[0].text = "Another end".into());
    let x = plain(&x);
    for p in &PARTS[..5] {
        assert!(x.contains(&plain(p)), "{p}\nis not in\n{x}");
    }
    assert!(x.contains("Another end") && !x.contains("The last one"));
    let d = docx::read_whole(&out, false, true).unwrap();
    assert_eq!(d.paras.len(), 6);
    // The styles stay too, with what the model does not know of them, and the lists that they use.
    let styles = part(&out, "word/styles.xml");
    for s in ["<w:caps/>", r#"w:styleId="Stripes""#, r#"w:styleId="Hyperlink""#, r#"w:styleId="Unused""#, "docDefaults"] {
        assert!(styles.contains(s), "{s}\nis not in\n{styles}");
    }
    let id = styles.split("<w:numId w:val=\"").nth(1).unwrap().split('"').next().unwrap();
    assert!(part(&out, "word/numbering.xml").contains(&format!("<w:num w:numId=\"{id}\"")), "{id}");
}

#[test]
fn headers_stay_and_a_changed_one_is_new() {
    let target = |out: &[u8], kind: &str| {
        let x = part(out, "word/document.xml");
        let id = x.split(&format!("<w:headerReference w:type=\"{kind}\" r:id=\"")).nth(1).unwrap().split('"').next().unwrap().to_string();
        let r = part(out, "word/_rels/document.xml.rels");
        let one = r.split("<Relationship ").find(|l| l.contains(&format!("Id=\"{id}\""))).unwrap();
        one.split("Target=\"").nth(1).unwrap().split('"').next().unwrap().to_string()
    };
    let (out, _) = saved(&file(), |d| d.paras.last_mut().unwrap().runs[0].text = "Another end".into());
    let first = target(&out, "default");
    assert!(part(&out, &format!("word/{first}")).contains(HEAD));
    assert!(part(&out, &format!("word/_rels/{first}.rels")).contains("https://example.org/head"));
    // The header of even pages is off now, and a person can turn it on in Word.
    assert!(part(&out, &format!("word/{}", target(&out, "even"))).contains("Even pages"));
    let (out, _) = saved(&file(), |d| {
        d.header = "Changed".into();
        d.hf_bodies.clear();
    });
    assert!(docx::read_whole(&out, false, true).unwrap().header.contains("Changed"));
}

#[test]
fn a_changed_cell_leaves_the_rest_of_its_table() {
    let (out, x) = saved(&file(), |d| {
        let mut b = documents_core::edit::word::WordEdit::new(d.clone());
        assert!(b.replace_all("South", "West", true, false) > 0);
        *d = b.doc.clone();
    });
    assert!(x.contains(r#"<w:tblStyle w:val="Stripes"/>"#) && x.contains(r#"<w:tr w:rsidR="00EE33FF">"#) && x.contains(r#"<w:p w:rsidR="00000001"><w:r><w:t>North</w:t></w:r></w:p>"#), "{x}");
    assert!(x.contains("West") && !x.contains("South"), "{x}");
    let d = docx::read_whole(&out, false, true).unwrap();
    assert_eq!(d.paras[4].table.as_ref().unwrap().rows, [["North", "West"]]);
}

#[test]
fn moved_and_new_paragraphs_take_their_place() {
    let (out, _) = saved(&file(), |d| {
        let p = d.paras.remove(0);
        d.paras.insert(2, p);
        let mut new = d.paras[0].clone();
        new.runs.truncate(1);
        new.runs[0].text = "New".into();
        d.paras.insert(1, new);
    });
    let d = docx::read_whole(&out, false, true).unwrap();
    let text: Vec<String> = d.paras.iter().map(|p| p.text()).collect();
    assert_eq!(text[..5], ["Indore", "New", "In a list", "Erster Satz", "A link and more"], "{text:?}");
}

#[test]
fn a_changed_style_is_not_lost() {
    let (out, x) = saved(&file(), |d| {
        d.looks.by_id.iter_mut().find(|l| l.0 == "Fancy").unwrap().1.color = 0x00AA00;
    });
    let d = docx::read_whole(&out, false, true).unwrap();
    assert_eq!(d.looks.id("Fancy").unwrap().color & 0xFF_FFFF, 0x00AA00);
    assert!(part(&out, "word/styles.xml").contains(r#"w:styleId="Stripes""#));
    assert!(x.contains(r#"<w:tblStyle w:val="Stripes"/>"#));
}
