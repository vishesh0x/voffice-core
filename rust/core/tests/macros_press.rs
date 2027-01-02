//! Buttons, shapes and controls of sheets show, and say which macro they start.
use documents_core::file::workbook::Workbook;
use documents_core::macros::press::{Missing, Press};
use documents_core::macros::{Language, Module, ModuleKind, Project};
use documents_core::sheet_objects::SheetObject;
use std::io::{Cursor, Read, Write};

const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn package(parts: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (n, t) in parts {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(t).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn part(b: &[u8], name: &str) -> String {
    let mut z = zip::ZipArchive::new(Cursor::new(b)).unwrap();
    let mut s = String::new();
    z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
    s
}

fn project() -> Project {
    let m = |name: &str, kind, text: &str| Module { name: name.into(), library: String::new(), kind, text: text.into() };
    Project {
        language: Language::Vba,
        name: "VBAProject".into(),
        modules: vec![
            m("Sheet1", ModuleKind::Document, "Private Sub GoButton_Click()\nEnd Sub\nSub Other()\nEnd Sub"),
            m("Module1", ModuleKind::Code, "Sub Print_All()\nEnd Sub\nPrivate Sub Hidden()\nEnd Sub\nSub Show(a, b)\nEnd Sub"),
        ],
        ..Default::default()
    }
}

fn starts(o: &SheetObject) -> Result<String, Missing> {
    o.press.as_ref().unwrap().find(&project(), "Sheet1").map(|f| format!("{}.{}({})", f.start.module, f.start.name, f.args.join(",")))
}

/// The data of an ActiveX button with the words "Go on".
fn button_data() -> Vec<u8> {
    let mut b = vec![0x40, 0x32, 0x05, 0xD7, 0x69, 0xCE, 0xCD, 0x11, 0xA7, 0x77, 0x00, 0xDD, 0x01, 0x14, 0x3C, 0x57];
    // Version, length, which values are there: words and size.
    b.extend([0, 2, 24, 0, 0x28, 0, 0, 0]);
    b.extend(0x8000_0005u32.to_le_bytes());
    b.extend(*b"Go on\0\0\0");
    b.extend(2000u32.to_le_bytes());
    b.extend(1000u32.to_le_bytes());
    b
}

fn sheet_file() -> Vec<u8> {
    let rels = |l: &[(&str, &str, &str)]| {
        let l: String = l.iter().map(|(id, kind, to)| format!("<Relationship Id=\"{id}\" Type=\"{R}/{kind}\" Target=\"{to}\"/>")).collect();
        format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{l}</Relationships>").into_bytes()
    };
    let old = |id: u32, top: u32, kind: &str, text: &str, more: &str| {
        format!("<v:shape id=\"_x0000_s{id}\" type=\"#_x0000_t201\" style=\"position:absolute\"><v:textbox><div style=\"text-align:center\"><font face=\"Georgia\" size=\"240\" color=\"#FF0000\">{text}</font></div></v:textbox><x:ClientData ObjectType=\"{kind}\"><x:Anchor>1, 0, {top}, 0, 3, 0, {}, 0</x:Anchor>{more}</x:ClientData></v:shape>", top + 2)
    };
    let vml = format!(
        "<xml xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\" xmlns:x=\"urn:schemas-microsoft-com:office:excel\">{}{}{}{}</xml>",
        old(1025, 1, "Button", "Print &amp; go", "<x:FmlaMacro>[0]!Print_All</x:FmlaMacro><x:TextHAlign>Center</x:TextHAlign>"),
        old(1026, 4, "Checkbox", "Agree", "<x:Checked>1</x:Checked>"),
        old(1027, 7, "Drop", "", "<x:FmlaRange>$A$1:$A$3</x:FmlaRange><x:Sel>2</x:Sel>"),
        old(1028, 10, "Pict", "", "").replace("position:absolute", "position:absolute;visibility:visible")
    );
    let anchor = |r: u32, what: &str| format!("<xdr:twoCellAnchor><xdr:from><xdr:col>5</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{r}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>7</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>{what}<xdr:clientData/></xdr:twoCellAnchor>", r + 2);
    let shape = |id: u32, name: &str, call: &str, more: &str| format!("<xdr:sp macro=\"{call}\" textlink=\"\"><xdr:nvSpPr><xdr:cNvPr id=\"{id}\" name=\"{name}\"{more}</xdr:cNvPr><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></xdr:spPr><xdr:txBody><a:bodyPr/><a:p><a:r><a:rPr sz=\"1200\"/><a:t>Print &amp; go</a:t></a:r></a:p></xdr:txBody></xdr:sp>");
    // Excel writes each control as a hidden shape here.
    let known = " hidden=\"1\"><a:extLst><a:ext uri=\"{63B3BB69-23CF-44E3-9099-C40C66FF867C}\"><a14:compatExt xmlns:a14=\"http://schemas.microsoft.com/office/drawing/2010/main\" spid=\"_x0000_s1025\"/></a:ext></a:extLst>";
    let drawing = format!(
        "<xdr:wsDr xmlns:xdr=\"http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"{R}\">{}{}{}{}</xdr:wsDr>",
        anchor(1, &shape(1025, "Button 1", "", known)),
        anchor(4, &shape(2, "Star", "[0]!'Show &quot;x&quot;, 2'", ">")),
        anchor(7, &shape(3, "Secret", "[0]!Print_All", " hidden=\"1\">")),
        anchor(10, "<xdr:pic macro=\"[0]!Module1.Hidden\"><xdr:nvPicPr><xdr:cNvPr id=\"4\" name=\"Logo\"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed=\"rId1\"/><a:stretch><a:fillRect/></a:stretch></xdr:blipFill><xdr:spPr><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></xdr:spPr></xdr:pic>")
    );
    let cells: String = ["Red", "Green", "Blue"].iter().enumerate().map(|(i, t)| format!("<row r=\"{0}\"><c r=\"A{0}\" t=\"inlineStr\"><is><t>{t}</t></is></c></row>", i + 1)).collect();
    let sheet = format!(
        "<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"{R}\"><sheetPr codeName=\"Sheet1\"/><sheetData>{cells}</sheetData><drawing r:id=\"rId1\"/><legacyDrawing r:id=\"rId2\"/><controls><control shapeId=\"1028\" r:id=\"rId3\" name=\"GoButton\"/></controls></worksheet>"
    );
    package(&[
        ("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"vml\" ContentType=\"application/vnd.openxmlformats-officedocument.vmlDrawing\"/><Default Extension=\"bin\" ContentType=\"application/vnd.ms-office.activeX\"/><Override PartName=\"/xl/activeX/activeX1.xml\" ContentType=\"application/vnd.ms-office.activeX+xml\"/></Types>".into()),
        ("_rels/.rels", rels(&[("rId1", "officeDocument", "xl/workbook.xml")])),
        ("xl/workbook.xml", format!("<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"{R}\"><sheets><sheet name=\"S\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>").into_bytes()),
        ("xl/_rels/workbook.xml.rels", rels(&[("rId1", "worksheet", "worksheets/sheet1.xml")])),
        ("xl/worksheets/sheet1.xml", sheet.into_bytes()),
        ("xl/worksheets/_rels/sheet1.xml.rels", rels(&[("rId1", "drawing", "../drawings/drawing1.xml"), ("rId2", "vmlDrawing", "../drawings/vmlDrawing1.vml"), ("rId3", "control", "../activeX/activeX1.xml")])),
        ("xl/drawings/drawing1.xml", drawing.into_bytes()),
        ("xl/drawings/_rels/drawing1.xml.rels", rels(&[("rId1", "image", "../media/image1.png")])),
        ("xl/drawings/vmlDrawing1.vml", vml.into_bytes()),
        ("xl/activeX/activeX1.xml", format!("<ax:ocx ax:classid=\"{{D7053240-CE69-11CD-A777-00DD01143C57}}\" ax:persistence=\"persistStreamInit\" r:id=\"rId1\" xmlns:ax=\"http://schemas.microsoft.com/office/2006/activeX\" xmlns:r=\"{R}\"/>").into_bytes()),
        ("xl/activeX/_rels/activeX1.xml.rels", rels(&[("rId1", "activeXControlBinary", "activeX1.bin")])),
        ("xl/activeX/activeX1.bin", button_data()),
        ("xl/media/image1.png", b"\x89PNG\r\n\x1a\n not a real picture".to_vec()),
    ])
}

fn text(o: &SheetObject) -> String {
    o.shapes.iter().flat_map(|s| s.lines.iter().map(|l| l.text.trim().to_string())).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("|")
}

#[test]
fn controls_of_excel_show_and_know_their_macro() {
    let check = |w: &Workbook| {
        let s = &w.book.sheets[0];
        let by = |t: &str| s.objects.iter().find(|o| text(o) == t).unwrap_or_else(|| panic!("no \"{t}\" in {:?}", s.objects.iter().map(text).collect::<Vec<_>>()));
        let button = by("Print & go");
        assert!(button.shows() && button.shapes[0].fill.is_some());
        assert_eq!(starts(button).as_deref(), Ok("Module1.Print_All()"));
        // A check box with its mark, and no macro.
        let check = by("Agree");
        assert_eq!((check.shapes.len(), check.press.clone()), (3, None));
        // The chosen row of the list.
        assert!(by("Green").shows());
        // An ActiveX button calls the procedure with its name in the module of the sheet, which others cannot call.
        assert_eq!(starts(by("Go on")).as_deref(), Ok("Sheet1.GoButton_Click()"));
        // A shape gives values to its macro; one that is hidden does not show.
        let star = s.objects.iter().find(|o| o.name == "Star").unwrap();
        assert_eq!(starts(star).as_deref(), Ok("Module1.Show(x,2)"));
        assert_eq!(s.objects.iter().filter(|o| !o.shows()).count(), 1);
        assert_eq!(s.pictures[0].file.as_ref().and_then(|f| f.press()), Some(&Press::Named("[0]!Module1.Hidden".into())));
    };
    let mut w = Workbook::read(&sheet_file(), "xlsx").unwrap();
    check(&w);
    let b = w.write("a.xlsx").unwrap();
    let vml = part(&b, "xl/drawings/vmlDrawing1.vml");
    assert!(vml.contains("[0]!Print_All") && vml.contains("ObjectType=\"Drop\""), "{vml}");
    check(&Workbook::read(&b, "xlsx").unwrap());
}

#[test]
fn a_macro_that_is_not_there_is_named() {
    let find = |p: Press| p.find(&project(), "Sheet1").map(|f| f.start.name);
    let named = |t: &str| find(Press::Named(t.into()));
    assert_eq!(named("[0]!Gone"), Err(Missing::Name("Gone".into())));
    assert_eq!(named("[1]!Print_All"), Err(Missing::Elsewhere));
    assert_eq!(named("Book.xlsm!Print_All").as_deref(), Ok("Print_All"));
    // It needs two values.
    assert_eq!(named("Show"), Err(Missing::Name("Show".into())));
    assert_eq!(find(Press::Control("Box".into())), Err(Missing::Nothing));
    assert_eq!(find(Press::Script("vnd.sun.star.script:Tools.Misc.Main?language=Basic&location=application".into())), Err(Missing::Elsewhere));
}

const NS: &str = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" xmlns:form=\"urn:oasis:names:tc:opendocument:xmlns:form:1.0\" xmlns:script=\"urn:oasis:names:tc:opendocument:xmlns:script:1.0\" xmlns:xlink=\"http://www.w3.org/1999/xlink\"";

fn event(name: &str, to: &str) -> String {
    format!("<office:event-listeners><script:event-listener script:language=\"ooo:script\" script:event-name=\"{name}\" xlink:href=\"vnd.sun.star.script:{to}?language=Basic&amp;location=document\" xlink:type=\"simple\"/></office:event-listeners>")
}

#[test]
fn controls_of_open_document_sheets_show_and_know_their_macro() {
    let at = |y: u32| format!("svg:x=\"6cm\" svg:y=\"{y}cm\" svg:width=\"3cm\" svg:height=\"1cm\"");
    let content = format!(
        "<office:document-content {NS}><office:body><office:spreadsheet><table:table table:name=\"S\"><office:forms><form:form form:name=\"F\">\
<form:button form:id=\"c1\" form:name=\"B\" form:label=\"Go\" form:printable=\"false\">{}</form:button><form:checkbox form:id=\"c2\" form:label=\"Agree\" form:current-state=\"checked\"/>\
<form:listbox form:id=\"c3\" form:dropdown=\"true\"><form:option form:label=\"Red\"/><form:option form:label=\"Green\" form:current-selected=\"true\"/></form:listbox></form:form></office:forms>\
<table:shapes><draw:control draw:control=\"c1\" {}/><draw:control draw:control=\"c2\" {}/><draw:control draw:control=\"c3\" {}/><draw:rect draw:name=\"R\" {}>{}<text:p>Box</text:p></draw:rect></table:shapes>\
<table:table-row><table:table-cell/></table:table-row></table:table></office:spreadsheet></office:body></office:document-content>",
        event("form:performaction", "Standard.Module1.Main"), at(1), at(3), at(5), at(7), event("dom:click", "Standard.Module1.Two%20")
    );
    let b = package(&[("mimetype", b"application/vnd.oasis.opendocument.spreadsheet".to_vec()), ("content.xml", content.into_bytes())]);
    let p = Project { language: Language::Basic, modules: vec![Module { name: "Module1".into(), library: "Standard".into(), kind: ModuleKind::Code, text: "Sub Main(oEvent)\nEnd Sub".into() }], ..Default::default() };
    let check = |w: &Workbook| {
        let o = &w.book.sheets[0].objects;
        assert_eq!(o.iter().map(text).collect::<Vec<_>>(), ["Go", "Agree", "Green", "Box"]);
        assert_eq!((o[0].screen_only, o[1].screen_only), (true, false));
        assert_eq!(o[0].press.as_ref().unwrap().find(&p, "").map(|f| f.start.name).as_deref(), Ok("Main"));
        assert_eq!((o[1].press.is_none(), o[2].press.is_none()), (true, true));
        assert_eq!(o[3].press.as_ref().unwrap().find(&p, ""), Err(Missing::Name("Standard.Module1.Two ".into())));
    };
    let mut w = Workbook::read(&b, "ods").unwrap();
    check(&w);
    check(&Workbook::read(&w.write("a.ods").unwrap(), "ods").unwrap());
}

fn write(d: &documents_core::doc::Doc, name: &str) -> Vec<u8> {
    documents_core::file::word::write(d, name.rsplit('.').next().unwrap(), 0, name).unwrap()
}

/// The text of the shapes that stand in the lines, and the macro of each piece of text that has one.
fn in_text(d: &documents_core::doc::Doc) -> (Vec<String>, Vec<Press>) {
    let runs = || d.paras.iter().flat_map(|p| &p.runs);
    (runs().filter_map(|r| r.art.as_ref()).map(|a| a.art.text()).collect(), runs().filter_map(Press::of_run).collect())
}

#[test]
fn a_button_of_an_open_document_text_shows_and_stays() {
    let content = format!(
        "<office:document-content {NS}><office:body><office:text><office:forms><form:form form:name=\"Order\" form:method=\"post\"><form:properties><form:property form:property-name=\"X\" office:value-type=\"string\" office:string-value=\"1\"/></form:properties>\
<form:button form:id=\"control1\" form:name=\"B\" form:label=\"Go &amp; see\" other:thing=\"1\">{}</form:button><form:checkbox xml:id=\"control2\" form:label=\"Agree\" form:current-state=\"checked\"/></form:form></office:forms>\
<text:p>Press <draw:control text:anchor-type=\"as-char\" svg:width=\"3cm\" svg:height=\"1cm\" draw:control=\"control1\"/> or not.</text:p>\
<text:p>Two<draw:control text:anchor-type=\"paragraph\" svg:x=\"2cm\" svg:y=\"1cm\" svg:width=\"3cm\" svg:height=\"1cm\" draw:control=\"control2\"/></text:p></office:text></office:body></office:document-content>",
        event("form:performaction", "Standard.Module1.Main")
    );
    let b = package(&[("mimetype", b"application/vnd.oasis.opendocument.text".to_vec()), ("content.xml", content.into_bytes())]);
    let check = |b: &[u8]| {
        let d = documents_core::file::word::read(b, "odt").unwrap();
        let (text, press) = in_text(&d);
        assert_eq!(text, ["Go & see"]);
        assert_eq!(press, [Press::Script("vnd.sun.star.script:Standard.Module1.Main?language=Basic&location=document".into())]);
assert_eq!(d.paras[0].text(), "Press \u{FFFC} or not.");
        // What an app draws knows the macro too.
        let seen: Vec<_> = d.paras.iter().flat_map(|p| documents_core::doc::show::scenes(p, &d.looks)).map(|s| s.press).collect();
        assert_eq!(seen, [Some(press[0].clone()), None]);
        let f = &d.paras[1].floats()[0];
        assert_eq!((f.art.text().as_str(), f.w.round(), Press::of_float(f)), ("Agree", 85.0, None));
        d
    };
    let d = check(&b);
    let saved = write(&d, "a.odt");
    check(&saved);
    let xml = part(&saved, "content.xml");
    // One form with its settings and both controls, and no name that the file does not declare.
    assert_eq!((xml.matches("<form:form ").count(), xml.matches("form:property-name=\"X\"").count(), xml.matches("<draw:control ").count()), (1, 1, 2), "{xml}");
    assert!(xml.contains("form:method=\"post\"") && !xml.contains("other:"), "{xml}");
    // Word has no such control: its look stays.
    let w = documents_core::file::word::read(&write(&d, "a.docx"), "docx").unwrap();
    assert_eq!(in_text(&w).0, ["Go & see"]);
}

#[test]
fn buttons_and_macro_fields_of_word_know_their_macro() {
    let rels = |l: &str| format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{l}</Relationships>").into_bytes();
    let field = |t: &str| format!("<w:p><w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> MACROBUTTON {t} </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r></w:p>");
    let doc = format!(
        "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"{R}\" xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\"><w:body>\
<w:p><w:r><w:object w:dxaOrig=\"1440\" w:dyaOrig=\"480\"><v:shape id=\"_x0000_i1025\" style=\"width:72pt;height:24pt\"><v:imagedata r:id=\"rId2\" o:title=\"\"/></v:shape><w:control r:id=\"rId1\" w:name=\"GoButton\" w:shapeid=\"_x0000_i1025\"/></w:object></w:r></w:p>{}{}</w:body></w:document>",
        field("Print_All Print it"),
        field("NoMacro Write here")
    );
    let b = package(&[
        ("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"bin\" ContentType=\"application/vnd.ms-office.activeX\"/><Default Extension=\"wmf\" ContentType=\"image/x-wmf\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/activeX/activeX1.xml\" ContentType=\"application/vnd.ms-office.activeX+xml\"/></Types>".into()),
        ("_rels/.rels", rels(&format!("<Relationship Id=\"rId1\" Type=\"{R}/officeDocument\" Target=\"word/document.xml\"/>"))),
        ("word/document.xml", doc.into_bytes()),
        ("word/_rels/document.xml.rels", rels(&format!("<Relationship Id=\"rId1\" Type=\"{R}/control\" Target=\"activeX/activeX1.xml\"/><Relationship Id=\"rId2\" Type=\"{R}/image\" Target=\"media/image1.wmf\"/>"))),
        ("word/activeX/activeX1.xml", format!("<ax:ocx ax:classid=\"{{D7053240-CE69-11CD-A777-00DD01143C57}}\" ax:persistence=\"persistStreamInit\" r:id=\"rId1\" xmlns:ax=\"http://schemas.microsoft.com/office/2006/activeX\" xmlns:r=\"{R}\"/>").into_bytes()),
        ("word/activeX/_rels/activeX1.xml.rels", rels("<Relationship Id=\"rId1\" Type=\"http://schemas.microsoft.com/office/2006/relationships/activeXControlBinary\" Target=\"activeX1.bin\"/>")),
        ("word/activeX/activeX1.bin", button_data()),
        ("word/media/image1.wmf", vec![0xD7, 0xCD, 0xC6, 0x9A, 0, 0]),
    ]);
    let mut p = project();
    p.modules[0].name = "ThisDocument".into();
    let check = |b: &[u8]| {
        let d = documents_core::file::word::read(b, "docx").unwrap();
        let (text, press) = in_text(&d);
        assert_eq!(text, ["Go on"]);
        assert_eq!(press, [Press::Control("GoButton".into()), Press::Named("Print_All".into())]);
        let seen: Vec<_> = d.paras.iter().flat_map(|p| documents_core::doc::show::scenes(p, &d.looks)).collect();
        assert_eq!(seen.iter().map(|s| s.press.clone()).collect::<Vec<_>>(), [Some(press[0].clone())]);
        assert_eq!(press.iter().map(|m| m.find(&p, "").unwrap().start.name).collect::<Vec<_>>(), ["GoButton_Click", "Print_All"]);
        d
    };
    let d = check(&b);
    check(&write(&d, "a.docx"));
    assert_eq!(in_text(&documents_core::file::word::read(&write(&d, "a.odt"), "odt").unwrap()).0, ["Go on"]);
}

#[test]
fn a_macro_can_ask_which_button_started_it() {
    use documents_core::edit::sheet::SheetEdit;
    use documents_core::macros::policy::Policy;
    use documents_core::macros::{run_on_sheet, Answer, Message, Screen, Start};
    struct Nobody;
    impl Screen for Nobody {
        fn message(&mut self, m: &Message) -> Answer {
            panic!("{}", m.text)
        }
        fn ask(&mut self, _: &str, _: &str, _: &str) -> Option<String> {
            None
        }
    }
    let run = |language, text: &str| {
        let p = Project { language, modules: vec![Module { name: "Module1".into(), library: String::new(), kind: ModuleKind::Code, text: text.into() }], ..Default::default() };
        let mut e = SheetEdit::new(Workbook::from_sheets(vec![documents_core::sheet::Sheet::named("S")]));
        let permit = Policy::default().allow(&p, false);
        let o = run_on_sheet(&Start { pressed: Some(("Button 7", "Go")), ..Start::new(&p, &permit, "", "Main") }, &mut e, "a.xlsm", Box::new(Nobody));
        assert_eq!(o.failure, None);
        o.printed.join("|")
    };
    assert_eq!(run(Language::Vba, "Sub Main()\nDebug.Print Application.Caller\nEnd Sub"), "Button 7");
    assert_eq!(run(Language::Basic, "Sub Main(oEvent)\nPrint oEvent.Source.Model.Name; \" \"; oEvent.Source.Model.Label; \" \"; oEvent.ActionCommand\nEnd Sub"), "Button 7 Go Go");
    // A macro that takes nothing gets nothing.
    assert_eq!(run(Language::Basic, "Sub Main\nPrint 1\nEnd Sub").trim(), "1");
}
