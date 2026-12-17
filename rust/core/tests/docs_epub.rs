//! EPUB 3 export: package layout, manifest, well-formed XHTML, navigation, pictures and notes.

use documents_core::docs::epub::write_epub;
use documents_core::docs::*;
use quick_xml::events::Event;
use std::collections::HashMap;
use std::io::{Cursor, Read};

const PNG: [u8; 16] = [0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
const JPEG: [u8; 6] = [0xFF, 0xD8, 0xFF, 0xE0, 0, 16];

fn p(style: ParaStyle, text: &str) -> Block {
    Block::Para(Paragraph::new(style, text))
}

fn book() -> Document {
    let mut table = Table {
        rows: vec![
            TableRow { header: true, cells: vec![Cell::with_text("Name"), Cell::with_text("Value")], height: 0.0 },
            TableRow { cells: vec![Cell::with_text("both columns"), Cell { covered: true, ..Default::default() }], ..Default::default() },
        ],
        ..Default::default()
    };
    table.rows[1].cells[0].col_span = 2;
    Document {
        title: "Ignored when a title is given".into(),
        author: "Asha & Co <Authors>".into(),
        blocks: vec![
            p(ParaStyle::Title, "My Book"),
            p(ParaStyle::Body, "A preface with a note¹."),
            p(ParaStyle::Heading(1), "Chapter One"),
            p(ParaStyle::Body, "Text & more <text>."),
            p(ParaStyle::Heading(2), "Section 1.1"),
            Block::Image(Image { bytes: PNG.to_vec(), ext: "png".into(), alt: "A figure".into(), ..Default::default() }),
            Block::Para(Paragraph {
                runs: vec![Run::new("See "), Run { link: Some("#target".into()), ..Run::new("the target") }, Run::new(" and the note²³.")],
                ..Default::default()
            }),
            p(ParaStyle::Heading(1), "Chapter Two"),
            Block::Para(Paragraph { bookmarks: vec!["target".into()], ..Paragraph::new(ParaStyle::Body, "Target paragraph, again¹.") }),
            Block::Image(Image { bytes: JPEG.to_vec(), ext: "jpg".into(), alt: String::new(), ..Default::default() }),
            Block::Image(Image { bytes: b"BM-not-core".to_vec(), ext: "bmp".into(), ..Default::default() }),
            Block::Table(table),
            p(ParaStyle::Bullet, "point"),
            p(ParaStyle::Bullet, "another point"),
            Block::Equation("E = mc^2".into()),
            p(ParaStyle::Heading(2), "Section 2.1 <&>"),
            p(ParaStyle::Code, "let x = 1;"),
            p(ParaStyle::Heading(1), "Chapter Three"),
            p(ParaStyle::Quote, "The end."),
        ],
        footnotes: (1..=24).map(|n| format!("Footnote {n} & <stuff>")).collect(),
        endnotes: vec!["Endnote one.".into()],
        ..Default::default()
    }
}

/// Every entry of the zip: name, compression, bytes.
fn unzip(bytes: &[u8]) -> Vec<(String, zip::CompressionMethod, Vec<u8>)> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).expect("a zip file");
    (0..z.len())
        .map(|i| {
            let mut f = z.by_index(i).unwrap();
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            (f.name().unwrap().to_string(), f.compression(), data)
        })
        .collect()
}

/// A parsed element: name, attributes (with prefixes), and the ids found in the file.
#[derive(Default)]
struct Parsed {
    elements: Vec<(String, HashMap<String, String>)>,
    ids: Vec<String>,
    text: String,
}

/// Parses XML strictly (balanced tags, one root, known entities, unique attributes) and collects elements and ids.
fn parse(name: &str, s: &str) -> Parsed {
    let mut out = Parsed::default();
    let mut r = quick_xml::Reader::from_str(s);
    r.config_mut().check_end_names = true;
    let (mut depth, mut roots) = (0i32, 0);
    loop {
        let ev = r.read_event().unwrap_or_else(|e| panic!("{name}: {e} at byte {}", r.buffer_position()));
        let is_start = matches!(ev, Event::Start(_));
        match ev {
            Event::Start(e) | Event::Empty(e) => {
                if depth == 0 {
                    roots += 1;
                }
                let mut attrs = HashMap::new();
                for a in e.attributes().with_checks(true) {
                    let a = a.unwrap_or_else(|err| panic!("{name}: bad attribute: {err}"));
                    let v = a.normalized_value(quick_xml::XmlVersion::Implicit1_0).unwrap_or_else(|err| panic!("{name}: {err}"));
                    let k = a.key.as_ref().to_string();
                    if k == "id" {
                        assert!(!out.ids.contains(&v.to_string()), "{name}: duplicate id {v}");
                        out.ids.push(v.to_string());
                    }
                    attrs.insert(k, v.to_string());
                }
                out.elements.push((e.name().as_ref().to_string(), attrs));
                if is_start {
                    depth += 1;
                }
            }
            Event::End(_) => depth -= 1,
            Event::Text(t) => out.text.push_str(&t.xml10_content()),
            Event::GeneralRef(g) => {
                let c = if g.is_char_ref() { g.resolve_char_ref().ok().flatten().map(String::from) } else { None };
                let c = c.or_else(|| quick_xml::escape::resolve_predefined_entity(&g).map(String::from));
                out.text.push_str(&c.unwrap_or_else(|| panic!("{name}: unknown entity &{};", &*g)));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    assert_eq!(depth, 0, "{name}: unclosed elements");
    assert_eq!(roots, 1, "{name}: one root element");
    out
}

fn files(epub: &[u8]) -> HashMap<String, Vec<u8>> {
    unzip(epub).into_iter().map(|(n, _, d)| (n, d)).collect()
}

fn text(files: &HashMap<String, Vec<u8>>, name: &str) -> String {
    String::from_utf8(files.get(name).unwrap_or_else(|| panic!("{name} missing")).clone()).unwrap()
}

/// Checks the package as a reading system would: container, manifest, spine, every file well-formed, every link resolves.
fn check_package(epub: &[u8]) -> HashMap<String, Vec<u8>> {
    let entries = unzip(epub);
    assert_eq!(entries[0].0, "mimetype", "mimetype comes first");
    assert_eq!(entries[0].1, zip::CompressionMethod::Stored, "mimetype is stored");
    assert_eq!(entries[0].2, b"application/epub+zip");
    // Readers find "mimetypeapplication/epub+zip" at byte 30.
    assert_eq!(&epub[30..58], b"mimetypeapplication/epub+zip");
    let files = files(epub);

    let container = parse("container.xml", &text(&files, "META-INF/container.xml"));
    let rootfile = container.elements.iter().find(|(n, _)| n == "rootfile").expect("rootfile");
    assert_eq!(rootfile.1["full-path"], "OEBPS/content.opf");
    assert_eq!(rootfile.1["media-type"], "application/oebps-package+xml");

    let opf = parse("content.opf", &text(&files, "OEBPS/content.opf"));
    let items: Vec<&HashMap<String, String>> = opf.elements.iter().filter(|(n, _)| n == "item").map(|(_, a)| a).collect();
    let mut by_id = HashMap::new();
    for it in &items {
        let href = &it["href"];
        let path = format!("OEBPS/{href}");
        assert!(files.contains_key(&path), "manifest item {href} is in the zip");
        assert!(by_id.insert(it["id"].clone(), href.clone()).is_none(), "manifest ids are unique");
        let mt = &it["media-type"];
        match href.rsplit('.').next().unwrap() {
            "xhtml" => assert_eq!(mt, "application/xhtml+xml"),
            "ncx" => assert_eq!(mt, "application/x-dtbncx+xml"),
            "css" => assert_eq!(mt, "text/css"),
            "png" => assert_eq!(mt, "image/png"),
            "jpg" => assert_eq!(mt, "image/jpeg"),
            other => panic!("unexpected file type {other}"),
        }
    }
    // Every file in the package (but the container files) is in the manifest.
    for name in files.keys() {
        if name == "mimetype" || name.starts_with("META-INF/") || name == "OEBPS/content.opf" {
            continue;
        }
        let href = name.strip_prefix("OEBPS/").expect("content under OEBPS/");
        assert!(by_id.values().any(|h| h == href), "{name} is in the manifest");
    }
    assert_eq!(items.iter().filter(|a| a.get("properties").map(String::as_str) == Some("nav")).count(), 1);
    let spine = opf.elements.iter().find(|(n, _)| n == "spine").expect("spine");
    assert_eq!(by_id[&spine.1["toc"]], "toc.ncx");
    for (_, a) in opf.elements.iter().filter(|(n, _)| n == "itemref") {
        assert!(by_id.contains_key(&a["idref"]), "spine refers to the manifest");
    }
    for n in ["dc:identifier", "dc:title", "dc:language", "meta"] {
        assert!(opf.elements.iter().any(|(e, _)| e == n), "{n} in metadata");
    }

    // Every XHTML file parses; every local link and image resolves.
    let parsed: HashMap<String, Parsed> = files
        .iter()
        .filter(|(n, _)| n.ends_with(".xhtml") || n.ends_with(".ncx"))
        .map(|(n, d)| (n.clone(), parse(n, std::str::from_utf8(d).unwrap())))
        .collect();
    for (name, doc) in &parsed {
        let content = text(&files, name);
        assert!(!content.contains("data:"), "{name}: no data URIs in an EPUB");
        for (el, attrs) in &doc.elements {
            let target = match el.as_str() {
                "a" => attrs.get("href"),
                "img" => attrs.get("src"),
                "content" => attrs.get("src"),
                "link" => attrs.get("href"),
                _ => None,
            };
            let Some(target) = target else { continue };
            if target.starts_with("http:") || target.starts_with("https:") || target.starts_with("mailto:") {
                continue;
            }
            let (file, frag) = target.split_once('#').map_or((target.as_str(), None), |(f, h)| (f, Some(h)));
            let file = if file.is_empty() { name.clone() } else { format!("OEBPS/{file}") };
            assert!(files.contains_key(&file), "{name}: link to {target} (missing file)");
            if let Some(frag) = frag {
                let ids = &parsed.get(&file).unwrap_or_else(|| panic!("{file} not parsed")).ids;
                assert!(ids.iter().any(|i| i == frag), "{name}: link to {target} (missing id)");
            }
        }
    }
    files
}

#[test]
fn package_is_valid() {
    let doc = book();
    let epub = write_epub(&doc, "My Book", "en-GB", "urn:uuid:12345678-1234-1234-1234-123456789abc", "2026-12-13T10:00:00Z").unwrap();
    let files = check_package(&epub);

    let opf = text(&files, "OEBPS/content.opf");
    assert!(opf.contains("<dc:identifier id=\"bookid\">urn:uuid:12345678-1234-1234-1234-123456789abc</dc:identifier>"));
    assert!(opf.contains("<dc:title>My Book</dc:title>"));
    assert!(opf.contains("<dc:language>en-GB</dc:language>"));
    assert!(opf.contains("<meta property=\"dcterms:modified\">2026-12-13T10:00:00Z</meta>"));
    assert!(opf.contains("Asha &amp; Co &lt;Authors&gt;"));

    // Chapters split at each Heading 1; the opening part before it is a chapter of its own.
    let chapters: Vec<&String> = files.keys().filter(|n| n.starts_with("OEBPS/chap")).collect();
    assert_eq!(chapters.len(), 4);
    let ch1 = text(&files, "OEBPS/chap1.xhtml");
    let ch2 = text(&files, "OEBPS/chap2.xhtml");
    let ch3 = text(&files, "OEBPS/chap3.xhtml");
    assert!(ch1.contains("My Book") && !ch1.contains("Chapter One"));
    assert!(ch2.contains("Chapter One") && ch2.contains("Section 1.1") && !ch2.contains("Chapter Two"));
    assert!(ch2.contains("Text &amp; more &lt;text&gt;."));

    // Pictures are files, referenced by path; the BMP is left out (not an EPUB core type).
    assert!(files.contains_key("OEBPS/images/image1.png"));
    assert!(files.contains_key("OEBPS/images/image2.jpg"));
    assert_eq!(files["OEBPS/images/image1.png"], PNG);
    assert!(ch2.contains("<img src=\"images/image1.png\" alt=\"A figure\"/>"));
    assert!(ch3.contains("<img src=\"images/image2.jpg\" alt=\"\"/>"));
    assert_eq!(files.keys().filter(|n| n.contains("images/")).count(), 2);

    // A link to a bookmark in another chapter points at that file.
    assert!(ch2.contains("<a href=\"chap3.xhtml#target\">the target</a>"));
    assert!(ch3.contains("<a id=\"target\"></a>"));

    // Footnotes follow the chapter that marks them; notes no chapter marks and endnotes go to notes.xhtml.
    assert!(ch1.contains("epub:type=\"noteref\"") && ch1.contains("<aside epub:type=\"footnote\" id=\"fn1\">"));
    assert!(ch2.contains("href=\"#fn23\"") && ch2.contains("id=\"fn23\""));
    assert!(ch3.contains("id=\"fn1\""), "note 1 is repeated where it is marked again");
    assert!(ch2.contains("Footnote 23 &amp; &lt;stuff&gt;"));
    let notes = text(&files, "OEBPS/notes.xhtml");
    assert!(notes.contains("id=\"fn2\"") && notes.contains("Footnote 24"));
    assert!(!notes.contains("id=\"fn23\""));
    assert!(notes.contains("Endnote one."));

    // Body markup comes from the HTML writer, in XHTML form.
    assert!(ch3.contains("<thead>") && ch3.contains("colspan=\"2\""));
    assert!(ch3.contains("<ul>") && ch3.contains("<li>another point"));
    assert!(ch3.contains("<span class=\"equation\">E = mc^2</span>"));
    assert!(ch3.contains("<pre>let x = 1;</pre>"));
    assert!(ch3.contains("xmlns:epub=\"http://www.idpf.org/2007/ops\""));
}

#[test]
fn navigation_lists_headings() {
    let epub = write_epub(&book(), "My Book", "en", "id-1", "2026-12-13T10:00:00Z").unwrap();
    let files = check_package(&epub);
    let nav = text(&files, "OEBPS/nav.xhtml");
    assert!(nav.contains("epub:type=\"toc\""));
    let parsed = parse("nav", &nav);
    let links: Vec<(String, String)> = {
        // Pair each link's href with its text, in order.
        let hrefs: Vec<String> = parsed.elements.iter().filter(|(n, _)| n == "a").map(|(_, a)| a["href"].clone()).collect();
        let labels = ["My Book", "Chapter One", "Section 1.1", "Chapter Two", "Section 2.1 <&>", "Chapter Three"];
        assert_eq!(hrefs.len(), labels.len(), "{nav}");
        hrefs.into_iter().zip(labels.iter().map(|s| s.to_string())).collect()
    };
    for (_, label) in &links {
        assert!(parsed.text.contains(label.as_str()), "{label} in nav");
    }
    assert!(links[0].0.starts_with("chap1.xhtml#"));
    assert!(links[1].0.starts_with("chap2.xhtml#"));
    assert!(links[5].0.starts_with("chap4.xhtml#"));
    // Heading 2 entries nest under their chapter.
    let nested = nav.find("Chapter One").unwrap() < nav.find("<ol>\n<li><a href=\"chap2.xhtml#sec-4\">Section 1.1</a>").unwrap();
    assert!(nested, "{nav}");

    let ncx = text(&files, "OEBPS/toc.ncx");
    let parsed = parse("ncx", &ncx);
    assert_eq!(parsed.elements.iter().filter(|(n, _)| n == "navPoint").count(), 6);
    let orders: Vec<u32> = parsed.elements.iter().filter(|(n, _)| n == "navPoint").map(|(_, a)| a["playOrder"].parse().unwrap()).collect();
    assert_eq!(orders, (1..=6).collect::<Vec<_>>());
    assert!(ncx.contains("<meta name=\"dtb:uid\" content=\"id-1\"/>"));
}

#[test]
fn document_without_headings() {
    let doc = Document { blocks: vec![p(ParaStyle::Body, "Just one paragraph.")], ..Default::default() };
    let epub = write_epub(&doc, "", "", "", "").unwrap();
    let files = check_package(&epub);
    assert!(files.contains_key("OEBPS/chap1.xhtml"));
    assert!(!files.contains_key("OEBPS/chap2.xhtml"));
    assert!(!files.contains_key("OEBPS/notes.xhtml"));
    let nav = text(&files, "OEBPS/nav.xhtml");
    assert!(nav.contains("<a href=\"chap1.xhtml\">Document</a>"), "{nav}");
    let opf = text(&files, "OEBPS/content.opf");
    assert!(opf.contains("<dc:language>en</dc:language>"));
    assert!(opf.contains("urn:voffice:"));
    assert!(!opf.contains("dc:creator"));

    // An empty document is still a valid package.
    let epub = write_epub(&Document::default(), "Empty", "fr", "x", "2026-01-01T00:00:00Z").unwrap();
    check_package(&epub);
}

#[test]
fn heading_first_makes_no_empty_chapter() {
    let doc = Document {
        blocks: vec![p(ParaStyle::Heading(1), "One"), p(ParaStyle::Body, "a"), p(ParaStyle::Heading(1), "Two"), p(ParaStyle::Body, "b")],
        language: "de".into(),
        ..Default::default()
    };
    let epub = write_epub(&doc, "T", "", "id", "2026-01-01T00:00:00Z").unwrap();
    let files = check_package(&epub);
    assert!(files.contains_key("OEBPS/chap2.xhtml") && !files.contains_key("OEBPS/chap3.xhtml"));
    assert!(text(&files, "OEBPS/chap1.xhtml").contains("xml:lang=\"de\""));
    assert!(text(&files, "OEBPS/chap1.xhtml").contains("<title>One</title>"));
}

/// Optional extra check with Python's zipfile and XML parser, when python3 is installed.
#[test]
fn python_reads_the_package() {
    let Ok(probe) = std::process::Command::new("python3").arg("--version").output() else { return };
    if !probe.status.success() {
        return;
    }
    let epub = write_epub(&book(), "My Book", "en", "id-py", "2026-12-13T10:00:00Z").unwrap();
    let path = std::env::temp_dir().join(format!("voffice-docs-epub-{}.epub", std::process::id()));
    std::fs::write(&path, &epub).unwrap();
    let script = r#"
import sys, zipfile, xml.dom.minidom
z = zipfile.ZipFile(sys.argv[1])
assert z.testzip() is None
names = z.namelist()
assert names[0] == 'mimetype' and z.getinfo('mimetype').compress_type == zipfile.ZIP_STORED
for n in names:
    if n.endswith(('.xhtml', '.opf', '.ncx', '.xml')):
        xml.dom.minidom.parseString(z.read(n))
print('ok', len(names))
"#;
    let out = std::process::Command::new("python3").arg("-I").arg("-c").arg(script).arg(&path).output().unwrap();
    let _ = std::fs::remove_file(&path);
    assert!(out.status.success(), "python: {}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("ok"));
}
