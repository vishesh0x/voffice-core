//! EPUB 3 writer (with an EPUB 2 `toc.ncx` for older readers). The body markup comes from [`super::html::Renderer`];
//! chapters start at each Heading 1, pictures are separate files, and footnotes follow the chapter that marks them.

use super::html::{
    accepted_text, doc_title, esc, esc_attr, heading_id, image_type, label_text, note_text_html, safe_href, sanitize_id, sanitize_lang,
    Renderer, STYLE_CSS,
};
use super::model::*;
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Write};
use std::ops::Range;

/// One entry of the table of contents.
struct NavEntry {
    /// 1 for titles and Heading 1, 2 for Heading 2.
    level: u8,
    label: String,
    href: String,
}

/// A picture written as its own file.
struct ImageFile {
    path: String,
    media_type: &'static str,
    bytes: Vec<u8>,
}

fn chapter_file(k: usize) -> String {
    format!("chap{}.xhtml", k + 1)
}

/// Splits the blocks into chapters at each Heading 1 (a heading at the very start does not make an empty chapter).
fn chapters(blocks: &[Block]) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, b) in blocks.iter().enumerate() {
        if i > start && matches!(b, Block::Para(p) if p.style == ParaStyle::Heading(1)) {
            out.push(start..i);
            start = i;
        }
    }
    out.push(start..blocks.len());
    out
}

/// Paragraphs of a block, those in table cells and text boxes included.
fn block_paras(b: &Block) -> Vec<&Paragraph> {
    match b {
        Block::Para(p) => vec![p],
        Block::Table(t) => t.rows.iter().flat_map(|r| r.cells.iter()).flat_map(|c| c.paras.iter()).collect(),
        Block::Shape(s) => s.paras.iter().collect(),
        _ => vec![],
    }
}

/// A small stable hash, for a made-up identifier when none is given.
fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// The document as an EPUB 3 file. `id` is the book's unique identifier (e.g. `urn:uuid:...`), `modified_utc` the
/// `dcterms:modified` time as `CCYY-MM-DDThh:mm:ssZ`. Empty `title` / `language` / `id` fall back to the document's own.
pub fn write_epub(doc: &Document, title: &str, language: &str, id: &str, modified_utc: &str) -> Result<Vec<u8>, String> {
    let title = if title.trim().is_empty() { doc_title(doc) } else { title.trim().to_string() };
    let lang = [sanitize_lang(language), sanitize_lang(&doc.language)].into_iter().find(|l| !l.is_empty()).unwrap_or_else(|| "en".into());
    let id = if id.trim().is_empty() { format!("urn:voffice:{:016x}", fnv(&format!("{title}\u{1}{}", doc.blocks.len()))) } else { id.trim().to_string() };
    let modified = if modified_utc.trim().is_empty() { "2000-01-01T00:00:00Z".to_string() } else { modified_utc.trim().to_string() };

    let ranges = chapters(&doc.blocks);
    let mut chapter_of = vec![0usize; doc.blocks.len()];
    for (k, r) in ranges.iter().enumerate() {
        for i in r.clone() {
            chapter_of[i] = k;
        }
    }

    // Pictures: one file each, found again by address while rendering.
    let mut images: Vec<ImageFile> = Vec::new();
    let mut image_href: HashMap<usize, String> = HashMap::new();
    for b in &doc.blocks {
        if let Block::Image(im) = b {
            let Some((ext, media_type)) = image_type(im) else { continue };
            // EPUB core media types only (BMP would need a fallback).
            if im.bytes.is_empty() || ext == "bmp" {
                continue;
            }
            let path = format!("images/image{}.{ext}", images.len() + 1);
            image_href.insert(im as *const Image as usize, path.clone());
            images.push(ImageFile { path, media_type, bytes: im.bytes.clone() });
        }
    }

    // Bookmarks: which chapter holds each, so links can cross files.
    let mut bookmark_chapter: HashMap<String, usize> = HashMap::new();
    for (i, b) in doc.blocks.iter().enumerate() {
        for p in block_paras(b) {
            for name in &p.bookmarks {
                bookmark_chapter.entry(sanitize_id(name)).or_insert(chapter_of[i]);
            }
        }
    }
    let link_href = |h: &str| -> Option<String> {
        match h.strip_prefix('#') {
            Some(name) => {
                let id = sanitize_id(name);
                bookmark_chapter.get(&id).map(|k| format!("{}#{id}", chapter_file(*k)))
            }
            None => safe_href(h),
        }
    };

    // Table of contents from titles and Heading 1 / 2.
    let mut nav: Vec<NavEntry> = Vec::new();
    for (i, b) in doc.blocks.iter().enumerate() {
        if let Block::Para(p) = b {
            let level = match p.style {
                ParaStyle::Title | ParaStyle::Heading(1) => 1,
                ParaStyle::Heading(2) => 2,
                _ => continue,
            };
            let label = label_text(p);
            if !label.is_empty() {
                nav.push(NavEntry { level, label, href: format!("{}#{}", chapter_file(chapter_of[i]), heading_id(i)) });
            }
        }
    }
    if nav.is_empty() {
        nav.push(NavEntry { level: 1, label: title.clone(), href: chapter_file(0) });
    }

    // Chapters.
    let mut files: Vec<(String, String)> = Vec::new();
    let mut used_notes: HashSet<usize> = HashSet::new();
    let mut image_src = |im: &Image| image_href.get(&(im as *const Image as usize)).cloned();
    for (k, r) in ranges.iter().enumerate() {
        let mut ren = Renderer::new(true, true, doc.footnotes.len(), &mut image_src, &link_href);
        let mut body = String::new();
        ren.blocks(&doc.blocks[r.clone()], Some(r.start), &mut body);
        if !ren.notes_used.is_empty() {
            body.push_str("<section class=\"footnotes\" epub:type=\"footnotes\">\n");
            for n in ren.notes_used.clone() {
                used_notes.insert(n);
                let text = doc.footnotes.get(n - 1).map(String::as_str).unwrap_or("");
                let number = if ren.note_ref_ids.contains(&n) { format!("<a href=\"#fnref{n}\">{n}</a>") } else { n.to_string() };
                let id_attr = if ren.claim_id(&format!("fn{n}")) { format!(" id=\"fn{n}\"") } else { String::new() };
                body.push_str(&format!("<aside epub:type=\"footnote\"{id_attr}><p>{number}. {}</p></aside>\n", note_text_html(text)));
            }
            body.push_str("</section>\n");
        }
        let chapter_title = doc.blocks[r.clone()]
            .iter()
            .find_map(|b| match b {
                Block::Para(p) if matches!(p.style, ParaStyle::Title | ParaStyle::Heading(_)) && !accepted_text(p).trim().is_empty() => {
                    Some(label_text(p))
                }
                _ => None,
            })
            .unwrap_or_else(|| title.clone());
        files.push((chapter_file(k), xhtml_page(&chapter_title, &lang, &body)));
    }

    // Notes no chapter marks, and endnotes, go to a last page.
    let mut notes_body = String::new();
    let loose: Vec<usize> = (1..=doc.footnotes.len()).filter(|n| !used_notes.contains(n)).collect();
    if !loose.is_empty() {
        notes_body.push_str("<section class=\"footnotes\" epub:type=\"footnotes\">\n<h1>Notes</h1>\n");
        for n in loose {
            notes_body.push_str(&format!(
                "<aside epub:type=\"footnote\" id=\"fn{n}\"><p>{n}. {}</p></aside>\n",
                note_text_html(&doc.footnotes[n - 1])
            ));
        }
        notes_body.push_str("</section>\n");
    }
    if !doc.endnotes.is_empty() {
        notes_body.push_str("<section class=\"endnotes\" epub:type=\"endnotes\">\n<h1>Endnotes</h1>\n<ol>\n");
        for (k, t) in doc.endnotes.iter().enumerate() {
            notes_body.push_str(&format!("<li id=\"en{}\" epub:type=\"endnote\">{}</li>\n", k + 1, note_text_html(t)));
        }
        notes_body.push_str("</ol>\n</section>\n");
    }
    if !notes_body.is_empty() {
        files.push(("notes.xhtml".into(), xhtml_page("Notes", &lang, &notes_body)));
    }

    let nav_xhtml = nav_page(&nav, &title, &lang);
    let ncx = ncx_file(&nav, &title, &id);
    let opf = opf_file(&title, &lang, &id, &modified, doc.author.trim(), &files, &images);

    // The package.
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflated = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut put = |name: &str, data: &[u8], compress: bool| -> Result<(), String> {
        z.start_file(name, if compress { deflated } else { stored }).map_err(|e| e.to_string())?;
        z.write_all(data).map_err(|e| e.to_string())
    };
    // The mimetype entry comes first and is not compressed, so readers can recognise the package.
    put("mimetype", b"application/epub+zip", false)?;
    put("META-INF/container.xml", CONTAINER.as_bytes(), true)?;
    put("OEBPS/content.opf", opf.as_bytes(), true)?;
    put("OEBPS/nav.xhtml", nav_xhtml.as_bytes(), true)?;
    put("OEBPS/toc.ncx", ncx.as_bytes(), true)?;
    put("OEBPS/style.css", STYLE_CSS.as_bytes(), true)?;
    for (name, content) in &files {
        put(&format!("OEBPS/{name}"), content.as_bytes(), true)?;
    }
    for im in &images {
        // Compressed pictures are stored as they are; SVG is text and compresses well.
        put(&format!("OEBPS/{}", im.path), &im.bytes, im.media_type == "image/svg+xml")?;
    }
    Ok(z.finish().map_err(|e| e.to_string())?.into_inner())
}

const CONTAINER: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>
<container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">
<rootfiles>
<rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/>
</rootfiles>
</container>
";

/// An EPUB 3 content document around `body`.
fn xhtml_page(title: &str, lang: &str, body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>
<!DOCTYPE html>
<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" lang=\"{lang}\" xml:lang=\"{lang}\">
<head>
<meta charset=\"utf-8\"/>
<title>{}</title>
<link rel=\"stylesheet\" type=\"text/css\" href=\"style.css\"/>
</head>
<body>
{body}</body>
</html>
",
        esc(title)
    )
}

/// Entries nested by level: (entry index, indexes of its Heading 2 children).
fn nav_tree(nav: &[NavEntry]) -> Vec<(usize, Vec<usize>)> {
    let mut tree: Vec<(usize, Vec<usize>)> = Vec::new();
    for (i, e) in nav.iter().enumerate() {
        match tree.last_mut() {
            Some(last) if e.level == 2 => last.1.push(i),
            _ => tree.push((i, Vec::new())),
        }
    }
    tree
}

fn nav_page(nav: &[NavEntry], title: &str, lang: &str) -> String {
    let mut body = String::from("<nav epub:type=\"toc\" id=\"toc\">\n<h1>Contents</h1>\n<ol>\n");
    for (top, kids) in nav_tree(nav) {
        let e = &nav[top];
        body.push_str(&format!("<li><a href=\"{}\">{}</a>", esc_attr(&e.href), esc(&e.label)));
        if !kids.is_empty() {
            body.push_str("\n<ol>\n");
            for k in kids {
                body.push_str(&format!("<li><a href=\"{}\">{}</a></li>\n", esc_attr(&nav[k].href), esc(&nav[k].label)));
            }
            body.push_str("</ol>\n");
        }
        body.push_str("</li>\n");
    }
    body.push_str("</ol>\n</nav>\n");
    xhtml_page(title, lang, &body)
}

fn nav_point(order: usize, e: &NavEntry) -> String {
    format!(
        "<navPoint id=\"np{order}\" playOrder=\"{order}\"><navLabel><text>{}</text></navLabel><content src=\"{}\"/>",
        esc(&e.label),
        esc_attr(&e.href)
    )
}

fn ncx_file(nav: &[NavEntry], title: &str, id: &str) -> String {
    let mut points = String::new();
    let mut order = 0;
    for (top, kids) in nav_tree(nav) {
        order += 1;
        points.push_str(&nav_point(order, &nav[top]));
        points.push('\n');
        for k in kids {
            order += 1;
            points.push_str(&nav_point(order, &nav[k]));
            points.push_str("</navPoint>\n");
        }
        points.push_str("</navPoint>\n");
    }
    let depth = if nav.iter().any(|e| e.level == 2) { 2 } else { 1 };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>
<ncx xmlns=\"http://www.daisy.org/z3986/2005/ncx/\" version=\"2005-1\">
<head>
<meta name=\"dtb:uid\" content=\"{}\"/>
<meta name=\"dtb:depth\" content=\"{depth}\"/>
<meta name=\"dtb:totalPageCount\" content=\"0\"/>
<meta name=\"dtb:maxPageNumber\" content=\"0\"/>
</head>
<docTitle><text>{}</text></docTitle>
<navMap>
{points}</navMap>
</ncx>
",
        esc_attr(id),
        esc(title)
    )
}

fn opf_file(title: &str, lang: &str, id: &str, modified: &str, author: &str, files: &[(String, String)], images: &[ImageFile]) -> String {
    let mut manifest = String::from(
        "<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>
<item id=\"ncx\" href=\"toc.ncx\" media-type=\"application/x-dtbncx+xml\"/>
<item id=\"css\" href=\"style.css\" media-type=\"text/css\"/>
",
    );
    let mut spine = String::new();
    for (k, (name, _)) in files.iter().enumerate() {
        let item = format!("doc{}", k + 1);
        manifest.push_str(&format!("<item id=\"{item}\" href=\"{}\" media-type=\"application/xhtml+xml\"/>\n", esc_attr(name)));
        spine.push_str(&format!("<itemref idref=\"{item}\"/>\n"));
    }
    for (k, im) in images.iter().enumerate() {
        manifest.push_str(&format!("<item id=\"img{}\" href=\"{}\" media-type=\"{}\"/>\n", k + 1, esc_attr(&im.path), im.media_type));
    }
    let creator = if author.is_empty() { String::new() } else { format!("<dc:creator id=\"creator\">{}</dc:creator>\n", esc(author)) };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>
<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"bookid\" xml:lang=\"{lang}\">
<metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">
<dc:identifier id=\"bookid\">{}</dc:identifier>
<dc:title>{}</dc:title>
<dc:language>{lang}</dc:language>
{creator}<meta property=\"dcterms:modified\">{}</meta>
</metadata>
<manifest>
{manifest}</manifest>
<spine toc=\"ncx\">
{spine}</spine>
</package>
",
        esc(id),
        esc(title),
        esc(modified)
    )
}
