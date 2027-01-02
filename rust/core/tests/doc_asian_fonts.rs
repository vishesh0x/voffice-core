//! A Word file names a font for Chinese, Japanese and Korean letters beside that of the other letters.

use documents_core::doc::{docx, odt, Doc, Looks, PStyle, Para, Run};
use std::io::{Cursor, Write};

const W: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";

fn word(body: &str, defaults: &str, lang: &str) -> Vec<u8> {
    let rel = |id: &str, kind: &str, to: &str| format!("<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}\" Target=\"{to}\"/>");
    let rels = |s: String| format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{s}</Relationships>");
    let parts = [
        ("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>".to_string()),
        ("_rels/.rels", rels(rel("a", "officeDocument", "word/document.xml"))),
        ("word/_rels/document.xml.rels", rels(rel("s", "styles", "styles.xml") + &rel("t", "theme", "theme/theme1.xml") + &rel("e", "settings", "settings.xml"))),
        ("word/settings.xml", format!("<w:settings {W}><w:themeFontLang w:val=\"en-US\" w:eastAsia=\"{lang}\"/></w:settings>")),
        ("word/theme/theme1.xml", "<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:themeElements><a:fontScheme><a:majorFont><a:latin typeface=\"Big\"/><a:ea typeface=\"Own\"/></a:majorFont><a:minorFont><a:latin typeface=\"Small\"/><a:ea typeface=\"\"/><a:font script=\"Jpan\" typeface=\"MS Mincho\"/><a:font script=\"Hans\" typeface=\"SimSun\"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>".into()),
        ("word/styles.xml", format!("<w:styles {W}><w:docDefaults><w:rPrDefault><w:rPr>{defaults}</w:rPr></w:rPrDefault></w:docDefaults><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style><w:style w:type=\"paragraph\" w:styleId=\"H\"><w:name w:val=\"H\"/><w:basedOn w:val=\"Normal\"/><w:rPr><w:rFonts w:eastAsia=\"SimHei\"/></w:rPr></w:style></w:styles>")),
        ("word/document.xml", format!("<w:document {W}><w:body>{body}</w:body></w:document>")),
    ];
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (n, t) in parts {
        z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn p(style: &str, rpr: &str, t: &str) -> String {
    format!("<w:p><w:pPr>{}</w:pPr><w:r><w:rPr>{rpr}</w:rPr><w:t xml:space=\"preserve\">{t}</w:t></w:r></w:p>", if style.is_empty() { String::new() } else { format!("<w:pStyle w:val=\"{style}\"/>") })
}

type Runs = Vec<(String, Option<String>)>;

fn runs(file: &[u8]) -> Vec<Runs> {
    docx::read_whole(file, false, true).unwrap().paras.iter().map(|p| p.runs.iter().map(|r| (r.text.clone(), r.font.clone())).collect()).collect()
}

fn of(l: &[(&str, &str)]) -> Runs {
    l.iter().map(|(t, f)| (t.to_string(), (!f.is_empty()).then(|| f.to_string()))).collect()
}

#[test]
fn letters_take_the_font_of_their_script() {
    let fonts = "<w:rFonts w:ascii=\"Times New Roman\" w:hAnsi=\"Times New Roman\" w:eastAsia=\"MS Gothic\"/>";
    let body = p("", "", "Word 日本、語 2 and") + &p("H", "", "中文") + &p("", "<w:rFonts w:ascii=\"Arial\" w:eastAsia=\"Batang\"/>", "한국 x") + &p("", "<w:rFonts w:ascii=\"MS Gothic\"/>", "日 a");
    let f = word(&body, fonts, "ja-JP");
    let want = [
        of(&[("Word ", ""), ("日本、語 ", "MS Gothic"), ("2 and", "")]),
        of(&[("中文", "SimHei")]),
        of(&[("한국 ", "Batang"), ("x", "Arial")]),
        of(&[("日 a", "MS Gothic")]),
    ];
    assert_eq!(runs(&f), want);
    // A save writes it as the font of these letters.
    let d = docx::read_whole(&f, false, true).unwrap();
    assert_eq!(runs(&docx::write(&d)), want);
}

#[test]
fn the_theme_names_it_for_the_language() {
    let of_theme = |k: &str| format!("<w:rFonts w:asciiTheme=\"minorHAnsi\" w:hAnsiTheme=\"minorHAnsi\" w:eastAsiaTheme=\"{k}EastAsia\"/>");
    let at = |k: &str, lang: &str| runs(&word(&p("", "", "日本"), &of_theme(k), lang))[0][0].1.clone();
    assert_eq!([at("minor", "ja-JP"), at("minor", "zh-CN"), at("minor", "ko-KR"), at("major", "ja-JP")], [Some("MS Mincho".into()), Some("SimSun".into()), None, Some("Own".into())]);
}

#[test]
fn each_kind_of_font() {
    let k = |n: &str| documents_core::office_more::font_family(Some(n));
    assert_eq!(["MS Mincho", "ＭＳ 明朝", "SimSun", "宋体", "PMingLiU", "Batang", "Noto Serif CJK JP"].map(k), [1; 7]);
    assert_eq!(["MS Gothic", "ＭＳ ゴシック", "SimHei", "Microsoft YaHei", "Malgun Gothic", "Gulim"].map(k), [0; 6]);
}

fn part(file: &[u8], name: &str) -> String {
    let mut s = String::new();
    std::io::Read::read_to_string(&mut zip::ZipArchive::new(Cursor::new(file)).unwrap().by_name(name).unwrap(), &mut s).unwrap();
    s
}

#[test]
fn writer_has_settings_of_their_own_for_them() {
    let run = Run { text: "日本 and".into(), b: true, size: 20.0, font: Some("MS Gothic".into()), ..Default::default() };
    let d = Doc::new(vec![Para::new(PStyle::H1, vec![Run { text: "中文".into(), ..Default::default() }]), Para::new(PStyle::Body, vec![run])], Looks::default_looks());
    let f = odt::write(&d);
    let x = part(&f, "content.xml");
    assert!(["style:font-name-asian=\"MS Gothic\"", "style:font-size-asian=\"20.00pt\"", "style:font-weight-asian=\"bold\""].iter().all(|a| x.contains(a)), "{x}");
    let h = part(&f, "styles.xml");
    let h = h.split("style:name=\"Heading_20_1\"").nth(1).unwrap().split("</style:style>").next().unwrap();
    assert!(h.contains("style:font-size-asian") && h.contains("style:font-weight-asian"), "{h}");
    // Without such letters the file says nothing of them.
    let plain = odt::write(&Doc::new(vec![Para::text_para(PStyle::Body, "x")], Looks::default_looks()));
    assert!(!(part(&plain, "styles.xml") + &part(&plain, "content.xml")).contains("-asian"));
    // What holds only for them is not for the others.
    let only = x.replace(" fo:font-weight=\"bold\"", "").replace(" fo:font-size=\"20.00pt\"", "").replace("style:font-name=\"MS Gothic\"", "");
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let mut from = zip::ZipArchive::new(Cursor::new(&f)).unwrap();
    for i in 0..from.len() {
        let mut e = from.by_index(i).unwrap();
        let name = e.name().unwrap().into_owned();
        let mut b = Vec::new();
        std::io::Read::read_to_end(&mut e, &mut b).unwrap();
        z.start_file(&name, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(if name == "content.xml" { only.as_bytes() } else { &b }).unwrap();
    }
    let back = odt::read_whole(&z.finish().unwrap().into_inner()).unwrap();
    let got: Vec<_> = back.paras[1].runs.iter().map(|r| (r.text.as_str(), r.b, r.size, r.font.as_deref())).collect();
    assert_eq!(got, [("日本 ", true, 20.0, Some("MS Gothic")), ("and", false, 0.0, None)]);
}
