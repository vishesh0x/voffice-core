//! Tests of the .docx reader and writer.
use super::*;

const REPORT: &[u8] = include_bytes!("../../../tests/fixtures/corpus/report.docx");
const LO_REPORT: &[u8] = include_bytes!("../../../tests/fixtures/corpus/lo-report.docx");
const COMMENTS: &[u8] = include_bytes!("../../../tests/fixtures/corpus/comments.docx");
const HF_NOTES: &[u8] = include_bytes!("../../../tests/fixtures/corpus/hf-notes.docx");
const COMPLEX: &[u8] = include_bytes!("../../../tests/fixtures/complex/complex.docx");

fn text_of(d: &Doc) -> String {
    let mut s = String::new();
    for p in &d.paras {
        s.push_str(&p.text());
        s.push('\n');
        if let Some(t) = &p.table {
            for row in &t.rows {
                s.push_str(&row.join("\t"));
                s.push('\n');
            }
        }
        if let Some(tb) = &p.text_box {
            s.push_str(&tb.text);
            s.push('\n');
        }
    }
    s
}

fn tiny_png() -> Vec<u8> {
    vec![
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 4, 0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65,
        84, 120, 218, 99, 252, 95, 15, 0, 3, 3, 2, 0, 239, 162, 167, 91, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ]
}

/// A minimal .docx package around `body` (plus extra parts), for reader features no fixture covers.
fn make_docx(body: &str, extra: &[(&str, &str)], rels_extra: &str) -> Vec<u8> {
    let document = format!(
        "<?xml version=\"1.0\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
         xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
         xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\" \
         xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\" \
         xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
         xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><w:body>{body}</w:body></w:document>"
    );
    let rels = format!(
        "<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rels_extra}</Relationships>"
    );
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, body) in [("word/document.xml", document.as_str()), ("word/_rels/document.xml.rels", rels.as_str())]
        .into_iter()
        .chain(extra.iter().copied())
    {
        zip.start_file(name, opts).unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// The Virek kit's header puts "VS-PRO · V1.0" after a tab (at the right) and its footer has text left and right of a
/// tab. The app showed both centred and ran the footer's two parts together. The tabs are kept, also in a saved copy.
#[test]
fn header_footer_tabs_are_kept() {
    let w = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";
    let hdr = format!("<w:hdr {w}><w:p><w:r><w:t xml:space=\"preserve\">\tVS-PRO \u{B7} V1.0</w:t></w:r></w:p></w:hdr>");
    let ftr = format!(
        "<w:ftr {w}><w:p><w:r><w:t>Virek Studio</w:t></w:r><w:r><w:t xml:space=\"preserve\">\tPage </w:t></w:r>\
         <w:fldSimple w:instr=\" PAGE \"><w:r><w:t>1</w:t></w:r></w:fldSimple></w:p></w:ftr>"
    );
    let body = "<w:p><w:r><w:t>Body</w:t></w:r></w:p><w:sectPr><w:headerReference w:type=\"default\" r:id=\"rH\"/>\
        <w:footerReference w:type=\"default\" r:id=\"rF\"/></w:sectPr>";
    let rels = "<Relationship Id=\"rH\" Target=\"header1.xml\"/><Relationship Id=\"rF\" Target=\"footer1.xml\"/>";
    let d = read(&make_docx(body, &[("word/header1.xml", &hdr), ("word/footer1.xml", &ftr)], rels), false, false).unwrap();
    assert_eq!(d.header, "\tVS-PRO \u{B7} V1.0");
    assert_eq!(d.footer, "Virek Studio\tPage {PAGE}");
    assert_eq!(notes::tab_parts(&d.header), [String::new(), String::new(), "VS-PRO \u{B7} V1.0".to_string()]);
    assert_eq!(notes::tab_parts(&d.footer), ["Virek Studio".to_string(), String::new(), "Page {PAGE}".to_string()]);
    assert_eq!(notes::tab_parts("a\tb\tc"), ["a".to_string(), "b".to_string(), "c".to_string()]);
    assert_eq!(notes::tab_parts("Only"), [String::new(), "Only".to_string(), String::new()]);
    let back = read(&write(&d), false, false).unwrap();
    assert_eq!(back.header, d.header);
    assert_eq!(back.footer, d.footer);
}

/// The Virek kit's header has a logo picture before a tab and a thin line under it; its footer has a line over it. The
/// app showed neither. Both are read, with the logo's tab place, and kept through a save.
/// Adds a picture part to a package that make_docx built (make_docx takes text parts only).
fn with_part(base: Vec<u8>, name: &str, bytes: &[u8]) -> Vec<u8> {
    let mut zin = zip::ZipArchive::new(Cursor::new(base)).unwrap();
    let mut zout = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    for i in 0..zin.len() {
        let mut f = zin.by_index(i).unwrap();
        let mut b = Vec::new();
        f.read_to_end(&mut b).unwrap();
        let n = f.name().unwrap().to_string();
        zout.start_file(n, opts).unwrap();
        zout.write_all(&b).unwrap();
    }
    zout.start_file(name, opts).unwrap();
    zout.write_all(bytes).unwrap();
    zout.finish().unwrap().into_inner()
}

fn fake_font(seed: u8) -> Vec<u8> {
    let mut f = vec![0u8, 1, 0, 0];
    f.extend((0..96u8).map(|i| i.wrapping_mul(7).wrapping_add(seed)));
    f
}

/// A download that was cut or changed at the end damages the list of files at the end of the package. The old Kotlin
/// reader read each file from its own header and opened such a file; the Rust reader said "Not a .docx file".
#[test]
fn a_damaged_file_list_still_opens() {
    let good = make_docx("<w:p><w:r><w:t>Still here</w:t></w:r></w:p>", &[], "");
    let text = |d: &Doc| d.paras.iter().flat_map(|p| p.runs.iter().map(|r| r.text.clone())).collect::<String>();
    // The end record's signature is broken: no central directory can be found.
    let mut bad = good.clone();
    let end = bad.windows(4).rposition(|w| w == b"PK\x05\x06").unwrap();
    bad[end + 1] = b'X';
    assert_eq!(text(&read(&bad, false, false).unwrap()), "Still here");
    // The end of the package is cut off.
    let cut = &good[..good.len() - 30];
    assert_eq!(text(&read(cut, false, false).unwrap()), "Still here");
    // A package written as a stream (sizes after each part, as LibreOffice writes) with a damaged list.
    let mut streamed = Vec::new();
    {
        let mut w = zip::ZipWriter::new_stream(&mut streamed);
        let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, part) in read_zip(&good).unwrap() {
            w.start_file(name, opt).unwrap();
            w.write_all(&part).unwrap();
        }
        w.finish().unwrap();
    }
    assert_eq!(text(&read(&streamed, false, false).unwrap()), "Still here");
    let cd = streamed.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    streamed[cd + 1] = b'X';
    assert_eq!(text(&read(&streamed, false, false).unwrap()), "Still here");
    // Bytes that are no package at all are still refused.
    assert!(read(b"not a zip", false, false).is_err());
}

/// The Virek kit embeds its fonts (Funnel Sans, Funnel Display, IBM Plex Mono). The app did not read them, so
/// all the text showed in the phone's fallback font. The embedded fonts are now read, made plain, and kept on save.
#[test]
fn embedded_fonts_are_read_and_kept() {
    let guid = "{50D73B1B-3CA3-47EC-9A0B-D7D79AA5602D}";
    let plain = fake_font(3);
    let mut odttf = plain.clone();
    xor_font(&mut odttf, &font_key(guid).unwrap());
    assert!(!is_font(&odttf));
    let table = format!(
        "<?xml version=\"1.0\"?><w:fonts xmlns:w=\"w\" xmlns:r=\"r\"><w:font w:name=\"Funnel Sans\"><w:embedRegular r:id=\"rIdFont1\" w:fontKey=\"{guid}\"/>\
         <w:embedBold r:id=\"rIdFont2\" w:fontKey=\"{guid}\"/></w:font><w:font w:name=\"MS Gothic\"/></w:fonts>"
    );
    let rels = "<?xml version=\"1.0\"?><Relationships><Relationship Id=\"rIdFont1\" Target=\"fonts/font1.odttf\"/>\
        <Relationship Id=\"rIdFont2\" Target=\"fonts/font2.odttf\"/></Relationships>";
    let base = make_docx("<w:p><w:r><w:t>Hi</w:t></w:r></w:p>", &[], "");
    let base = with_part(base, "word/fontTable.xml", table.as_bytes());
    let base = with_part(base, "word/_rels/fontTable.xml.rels", rels.as_bytes());
    // font2.odttf is named but not in the file: that font is left out, and the rest still loads.
    let bytes = with_part(base, "word/fonts/font1.odttf", &odttf);
    let d = read(&bytes, false, false).unwrap();
    assert_eq!(d.fonts, vec![DocFont { family: "Funnel Sans".into(), bold: false, italic: false, data: plain.clone() }]);
    let saved = write(&d);
    let z = read_zip(&saved).unwrap();
    let part = z.get("word/fonts/font1.odttf").expect("the font is written");
    assert!(!is_font(part), "the written font is obfuscated, as Word writes it");
    assert!(String::from_utf8_lossy(z.get("[Content_Types].xml").unwrap()).contains("obfuscatedFont"));
    assert_eq!(read(&saved, false, false).unwrap().fonts, d.fonts);
}

#[test]
fn a_font_part_that_is_not_a_font_is_left_out() {
    let table = "<?xml version=\"1.0\"?><w:fonts xmlns:w=\"w\" xmlns:r=\"r\"><w:font w:name=\"X\"><w:embedRegular r:id=\"f\" w:fontKey=\"{00000000-0000-0000-0000-000000000000}\"/></w:font></w:fonts>";
    let rels = "<?xml version=\"1.0\"?><Relationships><Relationship Id=\"f\" Target=\"fonts/x.odttf\"/></Relationships>";
    let base = make_docx("<w:p><w:r><w:t>Hi</w:t></w:r></w:p>", &[], "");
    let base = with_part(base, "word/fontTable.xml", table.as_bytes());
    let base = with_part(base, "word/_rels/fontTable.xml.rels", rels.as_bytes());
    let bytes = with_part(base, "word/fonts/x.odttf", b"this is not a font at all, only some text bytes");
    let d = read(&bytes, false, false).unwrap();
    assert!(d.fonts.is_empty());
    assert!(!read_zip(&write(&d)).unwrap().contains_key("word/fontTable.xml"));
}

/// The kit's own files, when KIT_DIR points at them: every embedded font loads.
#[test]
fn kit_fonts_load() {
    let Ok(dir) = std::env::var("KIT_DIR") else { return };
    let path = std::path::Path::new(&dir).join("01-Proposal-and-Quote.docx");
    let Ok(bytes) = std::fs::read(path) else { return };
    let d = read(&bytes, false, false).unwrap();
    let names: Vec<(String, bool)> = d.fonts.iter().map(|f| (f.family.clone(), f.bold)).collect();
    assert_eq!(names.len(), 6, "{names:?}");
    assert!(names.contains(&("IBM Plex Mono".into(), false)));
}

/// The Virek kit puts a 6 pt square before "PROPOSAL" in one paragraph. The app showed the square on a line of its own
/// above the label. A small inline picture before the text is now the paragraph's mark, also after a save.
#[test]
fn small_picture_before_text_stays_on_its_line() {
    let body = "<w:p><w:r><w:drawing><wp:inline><wp:extent cx=\"76200\" cy=\"76200\"/><a:graphic><a:graphicData><a:blip r:embed=\"rM\"/>\
        </a:graphicData></a:graphic></wp:inline></w:drawing></w:r><w:r><w:t xml:space=\"preserve\">  PROPOSAL</w:t></w:r></w:p>\
        <w:p><w:r><w:t>Next</w:t></w:r></w:p>";
    let rels = "<Relationship Id=\"rM\" Target=\"media/mark.png\"/>";
    let bytes = with_part(make_docx(body, &[], rels), "word/media/mark.png", &tiny_png());
    for d in [read(&bytes, false, false).unwrap(), read(&write(&read(&bytes, false, false).unwrap()), false, false).unwrap()] {
        assert_eq!(d.paras.len(), 2, "the mark must not become a paragraph of its own");
        assert_eq!(d.paras[0].text(), "  PROPOSAL");
        let mark = d.paras[0].mark.as_ref().expect("mark");
        assert_eq!(mark.bytes, tiny_png());
        assert!((mark.frac - 76_200.0 / TEXT_WIDTH_EMU).abs() < 0.001);
        assert!(d.paras[0].image.is_none());
    }
}

/// A large picture before text is still a picture block of its own.
#[test]
fn large_picture_before_text_is_a_block() {
    let body = "<w:p><w:r><w:drawing><wp:inline><wp:extent cx=\"2000000\" cy=\"2000000\"/><a:graphic><a:graphicData><a:blip r:embed=\"rM\"/>\
        </a:graphicData></a:graphic></wp:inline></w:drawing></w:r><w:r><w:t>Caption</w:t></w:r></w:p>";
    let rels = "<Relationship Id=\"rM\" Target=\"media/big.png\"/>";
    let d = read(&with_part(make_docx(body, &[], rels), "word/media/big.png", &tiny_png()), false, false).unwrap();
    assert_eq!(d.paras.len(), 2);
    assert!(d.paras[0].image.is_some() && d.paras[0].mark.is_none());
    assert!(d.paras.iter().all(|p| p.mark.is_none()));
}

/// The kit's header text "VS-PRO · V1.0" is 7 pt IBM Plex Mono in grey. The page drew it in the app's default font.
#[test]
fn header_text_look_is_kept() {
    let hdr = "<w:hdr xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:p><w:r><w:rPr><w:rFonts w:ascii=\"IBM Plex Mono\" w:hAnsi=\"IBM Plex Mono\"/>\
        <w:color w:val=\"6e6a60\"/><w:sz w:val=\"14\"/></w:rPr><w:t>VS-PRO</w:t></w:r></w:p></w:hdr>";
    let body = "<w:p><w:r><w:t>Body</w:t></w:r></w:p><w:sectPr><w:headerReference w:type=\"default\" r:id=\"rH\"/></w:sectPr>";
    let d = read(&make_docx(body, &[("word/header1.xml", hdr)], "<Relationship Id=\"rH\" Target=\"header1.xml\"/>"), false, false).unwrap();
    for d in [d.clone(), read(&write(&d), false, false).unwrap()] {
        assert_eq!(d.header, "VS-PRO");
        assert_eq!((d.header_art.font.as_str(), d.header_art.color.as_str(), d.header_art.size), ("IBM Plex Mono", "6E6A60", 7.0));
    }
}

#[test]
fn header_logo_and_lines_are_kept() {
    let w = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
        xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
        xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
        xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"";
    let hdr = format!(
        "<w:hdr {w}><w:p><w:pPr><w:pBdr><w:bottom w:val=\"single\" w:color=\"D9D5CB\" w:sz=\"4\" w:space=\"8\"/></w:pBdr>\
         <w:tabs><w:tab w:val=\"right\" w:pos=\"9638\"/></w:tabs></w:pPr>\
         <w:r><w:drawing><wp:inline><wp:extent cx=\"1114425\" cy=\"171450\"/><a:graphic><a:graphicData><a:blip r:embed=\"rId0\"/>\
         </a:graphicData></a:graphic></wp:inline></w:drawing></w:r><w:r><w:t xml:space=\"preserve\">\tVS-PRO</w:t></w:r></w:p></w:hdr>"
    );
    let ftr = format!("<w:ftr {w}><w:p><w:pPr><w:pBdr><w:top w:val=\"single\" w:color=\"auto\" w:sz=\"4\"/></w:pBdr></w:pPr><w:r><w:t>Virek</w:t></w:r></w:p></w:ftr>");
    let body = "<w:p><w:r><w:t>Body</w:t></w:r></w:p><w:sectPr><w:headerReference w:type=\"default\" r:id=\"rH\"/>\
        <w:footerReference w:type=\"default\" r:id=\"rF\"/></w:sectPr>";
    let rels = "<Relationship Id=\"rH\" Target=\"header1.xml\"/><Relationship Id=\"rF\" Target=\"footer1.xml\"/>";
    let hrels = "<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
        <Relationship Id=\"rId0\" Target=\"media/logo.png\"/></Relationships>";
    // make_docx takes text parts; the picture is added to the package afterwards.
    let base = make_docx(body, &[("word/header1.xml", &hdr), ("word/footer1.xml", &ftr), ("word/_rels/header1.xml.rels", hrels)], rels);
    let mut zin = zip::ZipArchive::new(Cursor::new(base)).unwrap();
    let mut zout = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    for i in 0..zin.len() {
        let mut f = zin.by_index(i).unwrap();
        let mut b = Vec::new();
        f.read_to_end(&mut b).unwrap();
        let name = f.name().unwrap().to_string();
        zout.start_file(name, opts).unwrap();
        zout.write_all(&b).unwrap();
    }
    zout.start_file("word/media/logo.png", opts).unwrap();
    zout.write_all(&tiny_png()).unwrap();
    let bytes = zout.finish().unwrap().into_inner();
    let d = read(&bytes, false, false).unwrap();
    assert_eq!(d.header, "\tVS-PRO");
    let pic = d.header_art.pic.as_ref().expect("header logo");
    assert_eq!(pic.bytes, tiny_png());
    assert!((pic.frac - 1_114_425.0 / TEXT_WIDTH_EMU).abs() < 0.001);
    assert_eq!(d.header_art.slot, 0);
    assert_eq!(d.header_art.rule, "D9D5CB");
    assert!(d.footer_art.pic.is_none());
    assert_eq!(d.footer_art.rule, "000000");
    let back = read(&write(&d), false, false).unwrap();
    assert_eq!(back.header, d.header);
    assert_eq!(back.header_art.slot, 0);
    assert_eq!(back.header_art.rule, "D9D5CB");
    assert_eq!(back.header_art.pic.as_ref().map(|p| p.bytes.clone()), Some(tiny_png()));
    assert_eq!(back.footer_art.rule, "000000");
    // A picture with no text after it is still kept.
    let mut only = d.clone();
    only.header = String::new();
    let back = read(&write(&only), false, false).unwrap();
    assert!(back.header_art.pic.is_some());
}

/// Each table line as the file draws it (the Virek kit: a dark 1 pt top rule, light lines inside, no outer sides), kept
/// through a save.
#[test]
fn table_lines_read_per_side_and_round_trip() {
    let body = "<w:tbl><w:tblPr><w:tblBorders><w:top w:val=\"single\" w:color=\"15140F\" w:sz=\"8\"/>\
        <w:left w:val=\"none\" w:color=\"FFFFFF\" w:sz=\"0\"/><w:bottom w:val=\"single\" w:color=\"D9D5CB\" w:sz=\"4\"/>\
        <w:right w:val=\"nil\"/><w:insideH w:val=\"none\" w:sz=\"0\"/><w:insideV w:val=\"single\" w:color=\"auto\" w:sz=\"4\"/>\
        </w:tblBorders></w:tblPr><w:tblGrid><w:gridCol w:w=\"2000\"/><w:gridCol w:w=\"2000\"/></w:tblGrid>\
        <w:tr><w:tc><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B</w:t></w:r></w:p></w:tc></w:tr></w:tbl>";
    let d = read(&make_docx(body, &[], ""), false, false).unwrap();
    let t = d.paras.iter().find_map(|p| p.table.as_ref()).unwrap();
    assert!(t.borders);
    let want = [
        Edge { width: 1.0, color: 0xFF15_140Fu32 as i32 },
        Edge::default(),
        Edge { width: 0.5, color: 0xFFD9_D5CBu32 as i32 },
        Edge::default(),
        Edge::default(),
        Edge { width: 0.5, color: 0 },
    ];
    assert_eq!(t.lines, want);
    let back = read(&write(&d), false, false).unwrap();
    assert_eq!(back.paras.iter().find_map(|p| p.table.as_ref()).unwrap().lines, want);
}

/// The Virek kit's title style has a 26 pt font and an exact 31 pt line. The line was taken against the 10 pt body
/// size (2.6 lines), so a title that wraps on a phone had a large gap between its lines.
#[test]
fn exact_line_uses_the_styles_own_font_size() {
    let styles = "<?xml version=\"1.0\"?><w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
        <w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val=\"20\"/></w:rPr></w:rPrDefault></w:docDefaults>\
        <w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style>\
        <w:style w:type=\"paragraph\" w:styleId=\"Title\"><w:name w:val=\"Title\"/><w:basedOn w:val=\"Normal\"/>\
        <w:pPr><w:spacing w:line=\"620\" w:lineRule=\"exact\"/></w:pPr><w:rPr><w:sz w:val=\"52\"/></w:rPr></w:style></w:styles>";
    let body = "<w:p><w:pPr><w:pStyle w:val=\"Title\"/></w:pPr><w:r><w:t>Project brief and onboarding</w:t></w:r></w:p>";
    let d = read(&make_docx(body, &[("word/styles.xml", styles)], ""), false, false).unwrap();
    let l = d.looks.of(&d.paras[0]);
    assert_eq!(l.size_pt, 26.0);
    assert!((l.line - 31.0 / (26.0 * 1.17)).abs() < 0.01, "line {}", l.line);
}

/// The Virek kit's lists use "–" and "·" marks; the app showed its own "•". The marks of the list that most
/// bullet paragraphs use are kept, also in a saved copy, and Symbol-font marks become Unicode.
#[test]
fn file_bullet_marks_are_kept() {
    let numbering = "<?xml version=\"1.0\"?><w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
        <w:abstractNum w:abstractNumId=\"1\"><w:lvl w:ilvl=\"0\"><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"\u{25CF}\"/></w:lvl></w:abstractNum>\
        <w:abstractNum w:abstractNumId=\"2\"><w:lvl w:ilvl=\"0\"><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"\u{2013}\"/></w:lvl>\
        <w:lvl w:ilvl=\"1\"><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"\u{F0B7}\"/></w:lvl>\
        <w:lvl w:ilvl=\"2\"><w:numFmt w:val=\"decimal\"/><w:lvlText w:val=\"%3.\"/></w:lvl></w:abstractNum>\
        <w:num w:numId=\"1\"><w:abstractNumId w:val=\"1\"/></w:num><w:num w:numId=\"2\"><w:abstractNumId w:val=\"2\"/></w:num></w:numbering>";
    let item = |num: u32, lvl: u32, t: &str| {
        format!("<w:p><w:pPr><w:numPr><w:ilvl w:val=\"{lvl}\"/><w:numId w:val=\"{num}\"/></w:numPr></w:pPr><w:r><w:t>{t}</w:t></w:r></w:p>")
    };
    let body = format!("{}{}{}{}", item(2, 0, "a"), item(2, 0, "b"), item(2, 1, "c"), item(1, 0, "d"));
    let d = read(&make_docx(&body, &[("word/numbering.xml", numbering)], ""), false, false).unwrap();
    assert_eq!(d.looks.bullet(0), "\u{2013}");
    assert_eq!(d.looks.bullet(1), "\u{2022}");
    // Level 2 is a number in the file: the app's own mark stands in.
    assert_eq!(d.looks.bullet(2), lists::bullet(2));
    let back = read(&write(&d), false, false).unwrap();
    assert_eq!(back.looks.bullet(0), "\u{2013}");
    assert_eq!(back.looks.bullet(1), "\u{2022}");
    assert_eq!(bullet_mark("o"), "\u{25E6}");
    assert_eq!(bullet_mark("\u{F0A7}"), "\u{25AA}");
    // A file with no bullets keeps the app's marks.
    assert!(read(&make_docx(&item(9, 0, "x"), &[], ""), false, false).unwrap().looks.bullets.is_empty());
}

/// A small mark before a label (the Virek kit's "PROPOSAL" line): the picture keeps its own size, comes before the
/// text, and takes the paragraph's alignment.
#[test]
fn small_picture_before_text_keeps_size_and_order() {
    let pic = |cx: u32| {
        format!(
            "<w:r><w:drawing><wp:inline><wp:extent cx=\"{cx}\" cy=\"{cx}\"/><a:graphic><a:graphicData><a:blip r:embed=\"rIdP\"/>\
             </a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"
        )
    };
    let body = format!(
        "<w:p>{}<w:r><w:t>PROPOSAL</w:t></w:r></w:p><w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:t>After</w:t></w:r>{}</w:p>",
        pic(76200),
        pic(2_000_000)
    );
    let base = make_docx(&body, &[], "<Relationship Id=\"rIdP\" Target=\"media/p.png\"/>");
    // Add the picture part to the package.
    let mut zr = zip::ZipArchive::new(Cursor::new(base)).unwrap();
    let mut zw = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    for i in 0..zr.len() {
        let mut f = zr.by_index(i).unwrap();
        let mut b = Vec::new();
        std::io::Read::read_to_end(&mut f, &mut b).unwrap();
        zw.start_file(f.name().unwrap().to_string(), opts).unwrap();
        zw.write_all(&b).unwrap();
    }
    zw.start_file("word/media/p.png", opts).unwrap();
    zw.write_all(&tiny_png()).unwrap();
    let d = read(&zw.finish().unwrap().into_inner(), false, false).unwrap();
    let kinds: Vec<&str> = d.paras.iter().map(|p| if p.image.is_some() { "pic" } else { "text" }).collect();
    // The small picture before "PROPOSAL" is that paragraph's mark, on its line; the large one is a block.
    assert_eq!(kinds, ["text", "text", "pic"]);
    let small = d.paras[0].mark.as_ref().unwrap();
    assert!(small.frac < 0.05, "a 6 pt mark stays small: {}", small.frac);
    assert_eq!(d.paras[0].align, 0);
    assert_eq!(d.paras[2].align, 1, "picture takes the paragraph's centre alignment");
}

#[test]
fn corpus_report_reads_and_round_trips() {
    for bytes in [REPORT, LO_REPORT] {
        let d = read(bytes, false, false).unwrap();
        let t = text_of(&d);
        for marker in ["Quarterly report", "Summary", "bold", "First bullet", "Step one", "Pens", "Second page"] {
            assert!(t.contains(marker), "missing {marker} in {t}");
        }
        assert!(d.paras.iter().any(|p| p.style == PStyle::Title || p.style == PStyle::H1));
        assert!(d.paras.iter().any(|p| p.style == PStyle::Bullet));
        assert!(d.paras.iter().any(|p| p.style == PStyle::Number));
        assert!(d.paras.iter().any(|p| p.image.is_some()), "picture kept");
        let table = d.paras.iter().find_map(|p| p.table.as_ref()).expect("table");
        assert_eq!(table.rows[0], vec!["Item", "Q1", "Q2"]);
        assert_eq!(table.rows[1][0], "Pens");
        let back = read(&write(&d), false, false).unwrap();
        let bt = text_of(&back);
        for marker in ["Quarterly report", "First bullet", "Pens", "Second page"] {
            assert!(bt.contains(marker), "round trip missing {marker}");
        }
        assert!(back.paras.iter().any(|p| p.table.is_some()));
        assert!(back.paras.iter().any(|p| p.image.is_some()));
    }
}

#[test]
fn corpus_comments_and_tracked_changes() {
    let d = read(COMMENTS, false, true).unwrap();
    assert_eq!(d.comments.len(), 1);
    assert!(d.comments[0].text.contains("Please check the travel line."));
    assert!(!d.comments[0].author.is_empty());
    assert!(d.comments[0].para.is_some());
    assert!(d.tracked_changes >= 1, "tracked count {}", d.tracked_changes);
    let runs: Vec<&Run> = d.paras.iter().flat_map(|p| p.runs.iter()).collect();
    assert!(runs.iter().any(|r| r.rev == 1), "insertion kept marked");
    assert!(runs.iter().any(|r| r.rev == 2), "deletion kept marked");
    assert_eq!(d.comments[0].quote, "The budget needs review before Friday.");
    assert_eq!(d.rev_author, "Ravi");
    let accepted = read(COMMENTS, false, false).unwrap();
    assert!(text_of(&accepted).contains("added"), "accepted keeps insertion");
    assert!(!text_of(&accepted).contains("removed"), "accepted drops deletion: {}", text_of(&accepted));
    let rejected = read(COMMENTS, true, false).unwrap();
    assert!(text_of(&rejected).contains("removed"), "rejected restores deletion");
    assert!(!text_of(&rejected).contains("added"), "rejected drops insertion");
    // Comments survive a save with quote and anchor.
    let back = read(&write(&d), false, true).unwrap();
    assert_eq!(back.comments.len(), 1);
    assert!(back.comments[0].text.contains("Please check"));
    assert!(!back.comments[0].quote.is_empty());
}

#[test]
fn corpus_header_footer_footnote() {
    let d = read(HF_NOTES, false, false).unwrap();
    assert!(d.header.contains("Acme Ltd"), "header {:?}", d.header);
    assert!(d.footer.contains("{PAGE}"), "footer {:?}", d.footer);
    assert_eq!(d.footnotes.len(), 1);
    assert!(d.footnotes[0].contains("A footnote from LibreOffice."));
    assert!(text_of(&d).contains('¹'), "footnote mark in text");
    let back = read(&write(&d), false, false).unwrap();
    assert!(back.header.contains("Acme Ltd"));
    assert!(back.footer.contains("{PAGE}"));
    assert_eq!(back.footnotes, d.footnotes);
}

#[test]
fn complex_docx_structure_and_round_trip() {
    let d = read(COMPLEX, false, true).unwrap();
    let t = text_of(&d);
    for marker in [
        "COMPLEX-DOCX-TITLE",
        "COMPLEX-DOCX-SUBTITLE",
        "COMPLEX-H1",
        "COMPLEX-H4",
        "COMPLEX-LINK",
        "COMPLEX-QUOTE",
        "COMPLEX-CODE",
        "COMPLEX-BULLET-0",
        "COMPLEX-NUM-7",
        "COMPLEX-TABLE-H0",
        "COMPLEX-MERGED-CELL",
        "COMPLEX-NESTED-HOST",
        "COMPLEX-FIGURE-CAPTION",
        "COMPLEX-EQUATION",
        "COMPLEX-FILLER-119",
        "नमस्ते",
    ] {
        assert!(t.contains(marker), "missing {marker}");
    }
    assert!(d.paras.len() > 150, "paras {}", d.paras.len());
    assert!(d.paras.iter().filter(|p| p.style.is_heading()).count() >= 6);
    assert!(d.paras.iter().any(|p| p.style == PStyle::Title));
    assert!(d.paras.iter().filter(|p| p.style == PStyle::Bullet).count() >= 18);
    assert!(d.paras.iter().filter(|p| p.style == PStyle::Number).count() >= 16);
    assert!(d.paras.iter().any(|p| p.level >= 2));
    assert!(d.paras.iter().any(|p| p.style_id.as_deref() == Some("Caption")), "caption style id");
    let runs: Vec<&Run> = d.paras.iter().flat_map(|p| p.runs.iter()).collect();
    assert!(runs.iter().any(|r| r.text.contains("bold-run") && r.b));
    assert!(runs.iter().any(|r| r.text.contains("italic-run") && r.i));
    assert!(runs.iter().any(|r| r.text.contains("underline-run") && r.u));
    assert!(runs.iter().any(|r| r.text.contains("strike-run") && r.strike));
    assert!(runs.iter().any(|r| r.text.contains("red-run") && r.color != 0));
    assert!(runs.iter().any(|r| r.link.as_deref().is_some_and(|l| l.contains("example.org"))));
    assert!(runs.iter().any(|r| r.va == 1));
    assert!(runs.iter().any(|r| r.rev == 1 && r.text.contains("COMPLEX-INSERTED")));
    assert!(runs.iter().any(|r| r.rev == 2 && r.text.contains("COMPLEX-DELETED")));
    assert!(d.paras.iter().any(|p| p.image.is_some()));
    let table = d.paras.iter().find_map(|p| p.table.as_ref()).expect("table");
    assert!(table.rows.len() >= 14, "rows {}", table.rows.len());
    assert_eq!(table.col_count(), 4);
    assert_eq!(table.rows[0][0], "COMPLEX-TABLE-H0");
    // The merged row: text after the span sits at its grid column and survives a save.
    let merged_row = table.rows.iter().position(|r| r.iter().any(|c| c.contains("COMPLEX-MERGED-CELL"))).expect("merged row");
    assert_eq!(table.rows[merged_row][3], "999");
    assert!(table.spans.iter().any(|(k, s)| *k == (merged_row as u32, 0) && *s == (1, 3)), "spans {:?}", table.spans);
    assert!(d.header.contains("COMPLEX-HEADER"), "header {:?}", d.header);
    assert!(d.footer.contains("COMPLEX-FOOTER"), "footer {:?}", d.footer);
    assert!(d.first_header.contains("COMPLEX-FIRST-HEADER"), "first header {:?}", d.first_header);
    assert!(d.footnotes.iter().any(|f| f.contains("COMPLEX-FOOTNOTE-TEXT")));
    assert!(d.comments.iter().any(|c| c.text.contains("COMPLEX-COMMENT-TEXT")));
    assert!(d.comments.iter().any(|c| c.quote.contains("commented words")), "quotes {:?}", d.comments);

    let back = read(&write(&d), false, true).unwrap();
    let bt = text_of(&back);
    for marker in ["COMPLEX-DOCX-TITLE", "COMPLEX-MERGED-CELL", "999", "COMPLEX-FIGURE-CAPTION", "COMPLEX-FILLER-119"] {
        assert!(bt.contains(marker), "round trip missing {marker}");
    }
    assert!(back.paras.iter().any(|p| p.table.is_some()));
    assert!(back.paras.iter().any(|p| p.image.is_some()));
    assert!(back.header.contains("COMPLEX-HEADER"));
    assert!(back.first_header.contains("COMPLEX-FIRST-HEADER"));
    assert!(back.footnotes.iter().any(|f| f.contains("COMPLEX-FOOTNOTE-TEXT")));
}

#[test]
fn synthetic_full_round_trip() {
    let mut looks = Looks::default_looks();
    let custom_look = Look { font: "Georgia".into(), size_pt: 14.0, color: 0xFF112233u32 as i32, bold: true, before: 6.0, after: 6.0, line: 1.5, align: 1, ..Look::default() };
    looks.by_id.push(("VofficeCustom:My Style".into(), custom_look.clone()));
    let own_look = Look { font: "Verdana".into(), size_pt: 18.0, color: 0xFF445566u32 as i32, ..Look::default() };
    looks.by_id.push(("P2".into(), own_look.clone()));
    looks.page = PageSetup { w: 841.9, h: 595.3, left: 54.0, right: 54.0, top: 54.0, bottom: 54.0, cols: 2, col_gap: 24.0, line_numbers: true, color: 0, ..Default::default() };

    let mut paras: Vec<Para> = Vec::new();
    paras.push(Para::text_para(PStyle::Title, "My Title"));
    let mut own = Para::text_para(PStyle::H1, "Own heading");
    own.style_id = Some("P2".into());
    paras.push(own);
    let mut custom = Para::text_para(PStyle::Body, "Custom styled");
    custom.style_id = Some("VofficeCustom:My Style".into());
    paras.push(custom);
    let mut caption = Para::new(PStyle::Body, vec![Run { text: "Figure 1".into(), b: true, ..Run::default() }, Run::plain(": A caption")]);
    caption.style_id = Some("Caption".into());
    caption.align = 1;
    paras.push(caption);
    let mut rich = Para::new(
        PStyle::Body,
        vec![
            Run::plain("Plain "),
            Run { text: "boldred".into(), b: true, color: 0xFFFF0000u32 as i32, size: 14.0, font: Some("Courier New".into()), hl: 0xFFFFFF00u32 as i32, u: true, u_style: 3, spacing: 1.5, small_caps: true, ..Run::default() },
            Run { text: " link".into(), link: Some("https://example.org/x".into()), ..Run::default() },
            Run { text: " jump".into(), link: Some("#Target".into()), ..Run::default() },
            Run { text: " «First Name»".into(), ..Run::default() },
            Run::plain(" note¹"),
            Run { text: " inserted".into(), rev: 1, ..Run::default() },
            Run { text: " deleted".into(), rev: 2, ..Run::default() },
        ],
    );
    rich.align = 3;
    rich.before = Some(6.0);
    rich.after = Some(3.0);
    rich.line = Some(1.5);
    rich.indent = 18.0;
    rich.first_line = -9.0;
    rich.drop_cap = true;
    let rich_index = paras.len();
    paras.push(rich);
    let mut bullet = Para::text_para(PStyle::Bullet, "Bullet two");
    bullet.level = 2;
    paras.push(bullet);
    let mut number = Para::text_para(PStyle::Number, "Number one");
    number.level = 1;
    paras.push(number);

    let mut table = Table::new(
        vec![
            vec!["Head".into(), "B".into(), "".into()],
            vec!["x".into(), "y".into(), "z".into()],
            vec!["".into(), "w".into(), "v".into()],
        ],
        true,
        Some(vec![2.0, 1.0, 1.0]),
    );
    table.spans = vec![((0, 1), (1, 2)), ((1, 0), (2, 1))];
    table.shading = vec![((0, 0), 0xFFD9E2F3u32 as i32)];
    table.text_dir = vec![((1, 1), 2)];
    table.cell_pad = 9.0;
    table.border_style = 1;
    table.repeat_header = true;
    let mut cell_para = Para::new(PStyle::Body, vec![Run { text: "Head".into(), b: true, color: 0xFF0000FFu32 as i32, ..Run::default() }]);
    cell_para.align = 1;
    table.rich = vec![((0, 0), vec![cell_para])];
    let mut table_para = Para::default();
    table_para.table = Some(table);
    paras.push(table_para);

    let mut image = Image::from_raw(tiny_png(), 0.5).unwrap();
    image.crop_l = 0.1;
    image.crop_t = 0.2;
    image.rotation = 90;
    image.wrap = 2;
    let mut image_para = Para::default();
    image_para.image = Some(image);
    paras.push(image_para);

    let mut box_para = Para::default();
    box_para.text_box = Some(TextBox { text: "Boxed\ntext".into(), shape: 1, fill: 0xFF00FF00u32 as i32 });
    paras.push(box_para);

    let mut section_end = Para::text_para(PStyle::Body, "End of section one");
    section_end.section_break = true;
    paras.push(section_end);
    let mut page2 = Para::text_para(PStyle::Body, "Section two");
    page2.page_break = true;
    paras.push(page2);

    let mut doc = Doc::new(paras, looks);
    doc.header = "Head {PAGE}".into();
    doc.footer = "Foot {PAGES}".into();
    doc.first_page = true;
    doc.first_header = "First head".into();
    doc.first_footer = "First foot".into();
    doc.watermark = "DRAFT".into();
    doc.footnotes = vec!["The note text".into()];
    doc.rev_author = "Tester".into();
    doc.sections = vec![SectionProps { header: "Second head".into(), footer: "Second foot".into(), heads: None }];
    let image_index = doc.paras.iter().position(|p| p.image.is_some()).unwrap();
    doc.bookmarks = vec![
        Bookmark { name: "Target".into(), para: Some(rich_index) },
        Bookmark { name: "FigureMark".into(), para: Some(image_index) },
    ];
    doc.comments = vec![
        Comment {
            author: "Ann Author".into(),
            date: "2026-01-02T03:04:05Z".into(),
            text: "A comment".into(),
            para: Some(rich_index),
            quote: String::new(),
            ..Default::default()
        },
        Comment { author: "Bob".into(), date: String::new(), text: "On the picture".into(), para: Some(image_index), quote: String::new(), ..Default::default() },
    ];

    let bytes = write(&doc);
    assert!(bytes.starts_with(b"PK"));
    let back = read(&bytes, false, true).unwrap();
    let t = text_of(&back);
    for marker in ["My Title", "Own heading", "Custom styled", "Figure 1: A caption", "boldred", "«First Name»", "Bullet two", "Number one", "Boxed", "End of section one", "Section two"] {
        assert!(t.contains(marker), "missing {marker} in {t}");
    }
    assert_eq!(back.paras.len(), doc.paras.len(), "para count");
    assert_eq!(back.paras[1].style, PStyle::H1);
    assert_eq!(back.paras[1].style_id.as_deref(), Some("P2"));
    assert_eq!(back.looks.id("P2").map(|l| l.font.as_str()), Some("Verdana"));
    assert_eq!(back.paras[2].style_id.as_deref(), Some("VofficeCustom:My Style"));
    let cl = back.looks.id("VofficeCustom:My Style").expect("custom look");
    assert_eq!(cl.font, "Georgia");
    assert_eq!(cl.size_pt, 14.0);
    assert!(cl.bold);
    assert_eq!(back.paras[3].style_id.as_deref(), Some("Caption"));
    let rich_back = &back.paras[rich_index];
    assert_eq!(rich_back.align, 3);
    assert_eq!(rich_back.before, Some(6.0));
    assert_eq!(rich_back.after, Some(3.0));
    assert!(rich_back.drop_cap);
    let bold = rich_back.runs.iter().find(|r| r.text.contains("boldred")).expect("bold run");
    assert!(bold.b && bold.u && bold.u_style == 3 && bold.small_caps);
    assert_eq!(bold.color, 0xFFFF0000u32 as i32);
    assert_eq!(bold.hl, 0xFFFFFF00u32 as i32);
    assert_eq!(bold.font.as_deref(), Some("Courier New"));
    assert!(rich_back.runs.iter().any(|r| r.link.as_deref() == Some("https://example.org/x")));
    assert!(rich_back.runs.iter().any(|r| r.link.as_deref() == Some("#Target")));
    assert!(rich_back.runs.iter().any(|r| r.rev == 1 && r.text.contains("inserted")));
    assert!(rich_back.runs.iter().any(|r| r.rev == 2 && r.text.contains("deleted")));
    assert_eq!(back.tracked_changes, 2);
    assert_eq!(back.rev_author, "Tester");
    assert_eq!(back.footnotes, vec!["The note text".to_string()]);
    let bullet_back = back.paras.iter().find(|p| p.text() == "Bullet two").unwrap();
    assert_eq!((bullet_back.style, bullet_back.level), (PStyle::Bullet, 2));
    let number_back = back.paras.iter().find(|p| p.text() == "Number one").unwrap();
    assert_eq!((number_back.style, number_back.level), (PStyle::Number, 1));

    let table_back = back.paras.iter().find_map(|p| p.table.as_ref()).expect("table back");
    assert_eq!(table_back.rows, doc.paras.iter().find_map(|p| p.table.as_ref()).unwrap().rows);
    assert!(table_back.borders && table_back.repeat_header);
    assert_eq!(table_back.border_style, 1);
    assert_eq!(table_back.cell_pad, 9.0);
    assert!(table_back.spans.contains(&((0, 1), (1, 2))), "spans {:?}", table_back.spans);
    assert!(table_back.spans.contains(&((1, 0), (2, 1))), "spans {:?}", table_back.spans);
    assert!(table_back.shading.contains(&((0, 0), 0xFFD9E2F3u32 as i32)));
    assert!(table_back.text_dir.contains(&((1, 1), 2)));
    let rich_cell = table_back.rich_at(0, 0).expect("rich cell");
    assert!(rich_cell[0].runs[0].b);
    assert_eq!(rich_cell[0].align, 1);

    let image_back = back.paras.iter().find_map(|p| p.image.as_ref()).expect("image back");
    assert_eq!(image_back.ext, "png");
    assert!((image_back.frac - 0.5).abs() < 0.01, "frac {}", image_back.frac);
    assert!((image_back.crop_l - 0.1).abs() < 0.001 && (image_back.crop_t - 0.2).abs() < 0.001);
    assert_eq!(image_back.rotation, 90);
    assert_eq!(image_back.wrap, 2);

    let box_back = back.paras.iter().find_map(|p| p.text_box.as_ref()).expect("text box back");
    assert_eq!(box_back.text, "Boxed\ntext");
    assert_eq!(box_back.shape, 1);
    assert_eq!(box_back.fill, 0xFF00FF00u32 as i32);

    assert!(back.paras.iter().any(|p| p.section_break && p.text() == "End of section one"));
    assert!(back.paras.iter().any(|p| p.page_break && p.text() == "Section two"));
    assert_eq!(back.header, "Head {PAGE}");
    assert_eq!(back.footer, "Foot {PAGES}");
    assert!(back.first_page);
    assert_eq!(back.first_header, "First head");
    assert_eq!(back.first_footer, "First foot");
    assert_eq!(back.watermark, "DRAFT");
    assert_eq!(back.sections.len(), 1);
    assert_eq!(back.sections[0].header, "Second head");
    assert_eq!(back.sections[0].footer, "Second foot");
    assert_eq!(back.looks.page.cols, 2);
    assert!(back.looks.page.line_numbers);
    assert!(back.looks.page.w > back.looks.page.h, "landscape kept");
    assert_eq!(back.bookmarks.len(), 2);
    assert_eq!(back.bookmarks[0].name, "Target");
    assert_eq!(back.bookmarks[0].para, Some(rich_index));
    assert_eq!(back.bookmarks[1].name, "FigureMark");
    assert_eq!(back.bookmarks[1].para, Some(image_index));
    assert_eq!(back.comments.len(), 2);
    assert_eq!(back.comments[0].author, "Ann Author");
    assert_eq!(back.comments[0].para, Some(rich_index));
    assert!(back.comments[0].quote.contains("boldred"), "quote {:?}", back.comments[0].quote);
    assert_eq!(back.comments[1].para, Some(image_index));

    // Accept / reject of the same written file.
    let accepted = read(&bytes, false, false).unwrap();
    assert!(text_of(&accepted).contains("inserted"));
    assert!(!text_of(&accepted).contains("deleted"));
    let rejected = read(&bytes, true, false).unwrap();
    assert!(!text_of(&rejected).contains("inserted"));
    assert!(text_of(&rejected).contains("deleted"));
}

#[test]
fn omml_checkbox_sdt_and_notes_merge() {
    let body = concat!(
        "<w:p><w:r><w:t>Eq </w:t></w:r><m:oMath><m:f><m:num><m:r><m:t>a</m:t></m:r></m:num>",
        "<m:den><m:r><m:t>b</m:t></m:r></m:den></m:f><m:sSup><m:e><m:r><m:t>x</m:t></m:r></m:e>",
        "<m:sup><m:r><m:t>2</m:t></m:r></m:sup></m:sSup></m:oMath></w:p>",
        "<w:p><w:sdt><w:sdtPr><w14:checkbox><w14:checked w14:val=\"1\"/></w14:checkbox></w:sdtPr>",
        "<w:sdtContent><w:r><w:t>☑</w:t></w:r></w:sdtContent></w:sdt><w:r><w:t> done</w:t></w:r></w:p>",
        "<w:p><w:sdt><w:sdtPr><w14:checkbox><w14:checked w14:val=\"0\"/></w14:checkbox></w:sdtPr>",
        "<w:sdtContent><w:r><w:t>☐</w:t></w:r></w:sdtContent></w:sdt><w:r><w:t> todo</w:t></w:r></w:p>",
        "<w:p><w:sdt><w:sdtPr/><w:sdtContent><w:r><w:t>controlled</w:t></w:r></w:sdtContent></w:sdt></w:p>",
        "<w:p><w:r><w:t>foot</w:t></w:r><w:r><w:footnoteReference w:id=\"5\"/></w:r>",
        "<w:r><w:t> end</w:t></w:r><w:r><w:endnoteReference w:id=\"7\"/></w:r></w:p>",
    );
    let footnotes = "<?xml version=\"1.0\"?><w:footnotes xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
                     <w:footnote w:type=\"separator\" w:id=\"-1\"><w:p/></w:footnote>\
                     <w:footnote w:id=\"5\"><w:p><w:r><w:t>Foot text</w:t></w:r></w:p></w:footnote></w:footnotes>";
    let endnotes = "<?xml version=\"1.0\"?><w:endnotes xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
                    <w:endnote w:id=\"7\"><w:p><w:r><w:t>End text</w:t></w:r></w:p></w:endnote></w:endnotes>";
    let d = read(&make_docx(body, &[("word/footnotes.xml", footnotes), ("word/endnotes.xml", endnotes)], ""), false, false).unwrap();
    let t = text_of(&d);
    assert!(t.contains("Eq a/bx^2"), "equation text: {t}");
    assert!(t.contains("☑ done"), "checked box: {t}");
    assert!(t.contains("☐ todo"), "unchecked box: {t}");
    assert!(t.contains("controlled"));
    assert_eq!(d.footnotes, vec!["Foot text".to_string()]);
    assert_eq!(d.endnotes, vec!["End text".to_string()]);
    assert!(t.contains('¹') && t.contains('ⁱ'), "note marks: {t}");
    // Glyphs and equation text survive a save as ordinary text.
    let back = read(&write(&d), false, false).unwrap();
    let bt = text_of(&back);
    assert!(bt.contains('☑') && bt.contains('☐') && bt.contains("a/b"), "round trip: {bt}");
}

#[test]
fn undecodable_picture_gets_stand_in() {
    // An EMF the platform may or may not decode: kept as bytes, with a stand-in before it.
    let body = concat!(
        "<w:p><w:r><w:drawing><wp:inline><wp:extent cx=\"2865755\" cy=\"1000000\"/>",
        "<a:graphic><a:graphicData><pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">",
        "<pic:blipFill><a:blip r:embed=\"rId1\"/></pic:blipFill></pic:pic></a:graphicData></a:graphic>",
        "</wp:inline></w:drawing></w:r></w:p>",
        "<w:p><w:r><w:t>after</w:t></w:r></w:p>",
    );
    let rels = "<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/image1.emf\"/>";
    let bytes = make_docx(body, &[("word/media/image1.emf", "not really an emf")], rels);
    let d = read(&bytes, false, false).unwrap();
    assert_eq!(d.paras.len(), 3, "paras {:?}", d.paras.iter().map(|p| p.text()).collect::<Vec<_>>());
    assert!(d.paras[0].stand_in && d.paras[0].text().is_empty());
    let im = d.paras[1].image.as_ref().expect("image kept");
    assert_eq!(im.ext, "");
    assert_eq!((im.w, im.h), (0, 0));
    assert!((im.frac - 0.5).abs() < 0.01);
    assert_eq!(d.paras[2].text(), "after");
}

#[test]
fn invalid_and_empty() {
    assert!(read(b"plain words, not a word file", false, false).is_err());
    assert!(read(&make_docx("", &[], ""), false, false).is_ok());
    let empty = Doc::new(Vec::new(), Looks::default_looks());
    let back = read(&write(&empty), false, false).unwrap();
    assert_eq!(back.paras.len(), 1);
    assert!(back.paras[0].text().is_empty());
}

#[test]
fn tracked_changes_keep_their_authors_and_dates() {
    let run = |t: &str, rev: i32, who: &str, when: &str| Run { text: t.into(), rev, by: Some(std::sync::Arc::new(RevBy { author: who.into(), date: when.into() })), ..Default::default() };
    let runs = vec![Run::plain("a "), run("b", 1, "Ravi", "2024-02-03T04:05:06Z"), run("c", 1, "Asha", ""), run("d", 2, "Ravi", "2025-01-01T00:00:00Z"), Run { rev: 1, ..Run::plain("e") }];
    let mut doc = Doc::new(vec![Para::new(PStyle::Body, runs.clone())], Looks::default_looks());
    doc.rev_author = "Me".into();
    let back = read(&write(&doc), false, true).unwrap();
    let got = &back.paras[0].runs;
    assert_eq!(got.len(), 5);
    assert_eq!(got[..4], runs[..4]);
    assert_eq!(got[4].by.as_ref().map(|b| (b.author.as_str(), b.date.is_empty())), Some(("Me", false)));
}

#[test]
fn equations_stay_equations() {
    let eq = "<m:oMath><m:f><m:num><m:r><m:t>a</m:t></m:r></m:num><m:den><m:r><w:rPr><w:b/></w:rPr><m:t>b</m:t></m:r></m:den></m:f></m:oMath>";
    let body = format!("<w:p><w:r><w:t xml:space=\"preserve\">Eq </w:t></w:r>{eq}{eq}<w:r><w:t xml:space=\"preserve\"> end</w:t></w:r></w:p>");
    let mut d = read(&make_docx(&body, &[], ""), false, true).unwrap();
    assert_eq!(text_of(&d), "Eq a/ba/b end\n");
    let xml = |d: &Doc| String::from_utf8(read_zip(&write(d)).unwrap()["word/document.xml"].clone()).unwrap();
    let saved = xml(&d);
    assert_eq!(saved.matches("<m:oMath ").count(), 2, "{saved}");
    assert_eq!(saved.matches("<m:den>").count(), 2);
    assert_eq!(text_of(&read(&write(&d), false, true).unwrap()), "Eq a/ba/b end\n");
    // Changed text is text.
    d.paras[0].runs[1].text = "a/c".into();
    assert_eq!(xml(&d).matches("<m:oMath ").count(), 1);
}

#[test]
fn each_section_keeps_its_page() {
    let page = |w: f32, h: f32, left: f32| PageSetup { w, h, left, ..PageSetup::default() };
    let mut end = Para::new(PStyle::Body, vec![Run::plain("tall")]);
    end.section_break = true;
    end.section_page = Some(std::sync::Arc::new(page(612.0, 792.0, 90.0)));
    let mut pic = Para { image: Image::from_raw(tiny_png(), 0.5), ..Default::default() };
    pic.section_break = true;
    pic.section_page = Some(std::sync::Arc::new(PageSetup { cols: 2, col_gap: 20.0, line_numbers: true, ..page(792.0, 612.0, 50.0) }));
    let mut d = Doc::new(vec![end, pic, Para::new(PStyle::Body, vec![Run::plain("last")])], Looks::default_looks());
    d.looks.page = page(595.0, 842.0, 60.0);
    let pages = d.section_pages();
    assert_eq!(pages.len(), 3);
    for _ in 0..3 {
        d = read(&write(&d), false, true).unwrap();
        assert_eq!(d.section_pages(), pages);
        let f = d.paras.iter().find_map(|p| p.image.as_ref()).unwrap().frac;
        assert!((f - 0.5).abs() < 0.001, "{f}");
    }
}
