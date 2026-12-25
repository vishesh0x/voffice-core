//! ODT/FODT reader/writer: a port of the Kotlin `Odf.readOdt` / `Odf.writeOdt` / `Odf.writeOdfPackage` and
//! `OdtLooks` (`Odf.kt`, `DocLook.kt`), with flat OpenDocument (`.fodt`) read as the package it stands for
//! (`FlatOdf` in `Xml.kt`), as the Kotlin `readZip` does for every ODF reader.
//!
//! Like the Kotlin codec this keeps named/automatic/custom (`VofficeCustom_…`) paragraph styles and their looks,
//! the master page's header/footer (incl. the ODF 1.3 first-page pair and `{PAGE}`/`{PAGES}` fields), sections
//! (a top-level `text:section` ending mid-document, later sections' header/footer from `VofficeSection…` master
//! pages), nested bullet/numbered lists, tables (spans, shading, text direction, cell padding, border style,
//! repeating header row, column widths, rich cell paragraphs), pictures (crop, rotation, wrap), footnotes and
//! endnotes, comments with their quoted words, tracked changes (accepted, or rejected on request), bookmarks,
//! captions, drop caps, text boxes/shapes, line-numbering configuration and hyperlinks. The Kotlin ODT codec
//! has no watermark or equation (MathML) handling, so neither does this one; a chart/formula object frame is
//! simply not a picture or text box, as in Kotlin.
//!
//! One difference forced by the platform split: a picture whose header Rust cannot read (or that still needs
//! the platform to re-encode it) cannot be shrunk here as `ImageBlock.from` does through the platform codec.
//! A readable-but-not-ready picture with no text around it therefore gets an empty stand-in paragraph before
//! it (as the RTF reader does), which the caller keeps only when the picture itself is left out; a picture
//! with an unreadable header leaves the same empty paragraph the Kotlin reader leaves when the codec fails,
//! marked as a stand-in.

use super::{DocFont, endnotes, endnotes::NoteRef, kt, lists, notes, runs, threads, Bookmark, Comment, Doc, DocError, Image, Look, Looks, PStyle, PageSetup, Para, Run, SectionProps, Table, TextBox};
use crate::xml::{esc, Item, Node};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read, Write};

const NS: &str = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" \
xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" \
xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" office:version=\"1.2\"";
const HDR: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>";
const CUSTOM_PREFIX: &str = "VofficeCustom:"; // DocModel.CUSTOM_PREFIX
const CAPTION_ID: &str = "Caption"; // DocModel.CAPTION_ID

/// `Odf.pt`: a length in points ("12pt", "0.5in", "1cm", "10mm", "16px", or a bare number), else None.
fn pt(s: Option<&str>) -> Option<f32> {
    let s = s?.trim();
    let b = s.as_bytes();
    let mut i = 0;
    if i < b.len() && b[i] == b'-' {
        i += 1;
    }
    let digits_start = i;
    while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
        i += 1;
    }
    if i == digits_start {
        return None;
    }
    let v: f32 = s[..i].parse().ok()?;
    let unit = s[i..].trim_start();
    Some(match unit {
        "cm" => v * 28.3465,
        "mm" => v * 2.83465,
        "in" => v * 72.0,
        "px" => v * 0.75,
        "" | "pt" => v,
        _ => return None,
    })
}

fn hex_color(v: Option<&str>) -> i32 {
    match v {
        Some(v) if v.starts_with('#') && v.len() == 7 => i64::from_str_radix(&v[1..], 16).map(|x| (0xFF000000i64 | x) as i32).unwrap_or(0),
        _ => 0,
    }
}

/// style:text-position: "super 58%", "sub 58%", or a raise in percent ("33% 58%", "-33% 58%").
fn position(v: Option<&str>) -> i32 {
    let first = match v {
        Some(v) => v.trim().split(' ').next().unwrap_or(""),
        None => return 0,
    };
    match first {
        "super" => 1,
        "sub" => 2,
        _ => match first.strip_suffix('%').and_then(|x| x.parse::<f32>().ok()) {
            Some(x) if x > 0.0 => 1,
            Some(x) if x < 0.0 => 2,
            _ => 0,
        },
    }
}

/// The number of spaces that a text:s stands for. A file can claim 4,000,000,000 (out of memory stops the app): more than
/// 1,000 in one place is never what the file means, so the count is capped there.
fn spaces(c: &Node) -> usize {
    c.attr("text:c").and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(1).clamp(1, 1000) as usize
}

/// Plain text of a paragraph-like node (keeps spaces/tabs); notes, annotations and picture alt text are not text.
fn ptext(n: &Node) -> String {
    let mut sb = String::new();
    for item in &n.order {
        match item {
            Item::Text(t) => sb.push_str(t),
            Item::Child(i) => {
                let c = &n.children[*i];
                match c.name.as_str() {
                    "text:s" => sb.push_str(&" ".repeat(spaces(c))),
                    "text:tab" => sb.push('\t'),
                    "text:line-break" => sb.push(' '),
                    "text:note" | "office:annotation" | "svg:desc" | "svg:title" => {}
                    _ => sb.push_str(&ptext(c)),
                }
            }
        }
    }
    sb
}

/// Text of a header / footer paragraph with its page fields as {PAGE} / {PAGES}.
fn field_text(n: &Node) -> String {
    let mut sb = String::new();
    for item in &n.order {
        match item {
            Item::Text(t) => sb.push_str(t),
            Item::Child(i) => {
                let c = &n.children[*i];
                match c.name.as_str() {
                    "text:page-number" => sb.push_str(notes::PAGE),
                    "text:page-count" => sb.push_str(notes::PAGES),
                    "text:tab" => sb.push('\t'),
                    "text:s" => sb.push_str(&" ".repeat(spaces(c))),
                    "svg:desc" | "svg:title" => {} // a picture's alt text, not text on the page
                    _ => sb.push_str(&field_text(c)),
                }
            }
        }
    }
    sb
}

/// Every descendant, in document order (the node itself is not included).
fn descendants<'a>(n: &'a Node, out: &mut Vec<&'a Node>) {
    for c in &n.children {
        out.push(c);
        descendants(c, out);
    }
}

// ------------------------------------------------------------------ packages (zip or flat)

const MAX_ENTRY: u64 = 64_000_000;
const MAX_TOTAL: u64 = 256_000_000;
const MAX_ENTRIES: usize = 20_000;

/// The entries of a package, as Kotlin's `readZip`: a flat OpenDocument file is read as the package it stands
/// for, and zip entries are read with bounds so a zip bomb fails instead of exhausting memory.
fn package(data: &[u8]) -> Result<HashMap<String, Vec<u8>>, DocError> {
    let xml_head = data.first() == Some(&b'<') || (data.len() >= 4 && data[0] == 0xEF && data[3] == b'<');
    if xml_head {
        if crate::office_logic::flat_odf_kind(data).is_some() {
            return flat_to_package(data);
        }
        return Err(DocError("Not a document package".into()));
    }
    // A damaged list of parts: the parts are read from their own headers, as ZipInputStream did (nothing readable: no
    // entries, so no content.xml either).
    let salvaged = || crate::zip_salvage::salvage(data).into_iter().collect::<HashMap<_, _>>();
    let mut zip = match zip::ZipArchive::new(Cursor::new(data)) {
        Ok(z) => z,
        Err(_) => return Ok(salvaged()),
    };
    let mut out: HashMap<String, Vec<u8>> = HashMap::new();
    let mut total: u64 = 0;
    for i in 0..zip.len() {
        let Ok(f) = zip.by_index(i) else { return Ok(salvaged()) };
        if f.is_dir() {
            continue;
        }
        if out.len() >= MAX_ENTRIES {
            return Err(DocError("Too many files inside the package".into()));
        }
        let name = f.name().map_err(|e| DocError(e.to_string()))?.into_owned();
        let mut bytes = Vec::new();
        // A bad checksum or bad compressed data: the bytes read up to the fault are kept, and the part is marked damaged
        // (one damaged picture refused the whole document before).
        if f.take(MAX_ENTRY + 1).read_to_end(&mut bytes).is_err() {
            out.insert(format!("{DAMAGED_MARK}{name}"), Vec::new());
        }
        if bytes.len() as u64 > MAX_ENTRY {
            return Err(DocError(format!("\u{201c}{name}\u{201d} inside the package is too large to open")));
        }
        total += bytes.len() as u64;
        if total > MAX_TOTAL {
            return Err(DocError("The package is too large to open".into()));
        }
        out.insert(name, bytes);
    }
    Ok(out)
}

/// A key in the package map that marks the part after it as damaged (no real part name starts with a NUL).
const DAMAGED_MARK: &str = "\u{0}damaged:";

/// Base64 as Java's MIME decoder reads it (anything outside the alphabet is skipped), or None when damaged.
fn base64_mime(s: &str) -> Option<Vec<u8>> {
    let mut vals: Vec<u8> = Vec::new();
    let mut pad = 0usize;
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                pad += 1;
                continue;
            }
            _ => continue,
        };
        if pad > 0 {
            return None;
        }
        vals.push(v);
    }
    if vals.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(vals.len() / 4 * 3 + 3);
    for chunk in vals.chunks(4) {
        let n = chunk.len();
        let mut acc: u32 = 0;
        for k in 0..4 {
            acc = (acc << 6) | *chunk.get(k).unwrap_or(&0) as u32;
        }
        out.push((acc >> 16) as u8);
        if n > 2 {
            out.push((acc >> 8) as u8);
        }
        if n > 3 {
            out.push(acc as u8);
        }
    }
    Some(out)
}

/// Removes ` xlink:href="…"` (either quote) from a tag's attribute text, as FlatOdf's regex does.
fn strip_href(attrs: &str) -> String {
    strip_attr(attrs, "xlink:href")
}

/// Removes ` name="…"` from a tag's attribute text (FlatOdf's attribute strips).
fn strip_attr(attrs: &str, name: &str) -> String {
    let mut s = attrs.to_string();
    loop {
        let Some(at) = s.find(name) else { break };
        if at == 0 || !s.as_bytes()[at - 1].is_ascii_whitespace() {
            break;
        }
        let rest = s[at + name.len()..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else { break };
        let rest = rest.trim_start();
        let Some(q) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') else { break };
        let Some(end) = rest[1..].find(q) else { break };
        let consumed = s.len() - rest.len() + 1 + end + 1;
        s.replace_range(at - 1..consumed, "");
    }
    s
}

/// Flat OpenDocument to the entries a zipped package would have (`FlatOdf.toPackage`, minus the manifest and
/// meta/settings parts no document reader looks at): embedded pictures become package files the reader finds
/// through xlink:href, embedded objects (charts) become their own folders, and the one office:document is
/// split into content.xml / styles.xml.
fn flat_to_package(data: &[u8]) -> Result<HashMap<String, Vec<u8>>, DocError> {
    let kind = crate::office_logic::flat_odf_kind(data).ok_or_else(|| DocError("Not an OpenDocument file".into()))?;
    let mut out: HashMap<String, Vec<u8>> = HashMap::new();
    let mime = format!(
        "application/vnd.oasis.opendocument.{}",
        match kind {
            "odt" => "text",
            "odp" => "presentation",
            _ => "spreadsheet",
        }
    );
    out.insert("mimetype".into(), mime.into_bytes());
    let text = String::from_utf8_lossy(data).into_owned();
    // Embedded pictures: <draw:image …><office:binary-data>base64</office:binary-data>
    let mut xml = String::with_capacity(text.len());
    let mut pos = 0usize;
    let mut n = 0usize;
    loop {
        let Some(rel) = text[pos..].find("<draw:image") else {
            xml.push_str(&text[pos..]);
            break;
        };
        let at = pos + rel;
        let after = at + "<draw:image".len();
        let boundary = text[after..].chars().next().map_or(false, |c| !(c.is_alphanumeric() || c == '_'));
        let Some(gt) = text[after..].find('>').map(|k| after + k) else {
            xml.push_str(&text[pos..]);
            break;
        };
        if !boundary {
            xml.push_str(&text[pos..gt + 1]);
            pos = gt + 1;
            continue;
        }
        let mut attrs = &text[after..gt];
        if let Some(a) = attrs.strip_suffix('/') {
            attrs = a;
        }
        let rest = text[gt + 1..].trim_start();
        let bin = rest.strip_prefix("<office:binary-data>").and_then(|r| {
            let end = r.find('<')?;
            r[end..].strip_prefix("</office:binary-data>").map(|tail| (&r[..end], text.len() - tail.len()))
        });
        let Some((b64, end)) = bin else {
            xml.push_str(&text[pos..gt + 1]);
            pos = gt + 1;
            continue;
        };
        xml.push_str(&text[pos..at]);
        match base64_mime(b64) {
            None => xml.push_str(&format!("<draw:image{attrs}>")),
            Some(bytes) => {
                let ext = if bytes.len() > 3 && bytes[0] == 0x89 && bytes[1] == b'P' {
                    "png"
                } else if bytes.len() > 2 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
                    "jpg"
                } else if bytes.len() > 3 && bytes[0] == b'G' && bytes[1] == b'I' {
                    "gif"
                } else {
                    "bin"
                };
                n += 1;
                let path = format!("Pictures/flat{n}.{ext}");
                out.insert(path.clone(), bytes);
                xml.push_str(&format!("<draw:image{} xlink:href=\"{path}\">", strip_href(attrs)));
            }
        }
        pos = end;
    }
    // Embedded objects (charts) are whole documents inside a draw:object; in a package each is its own folder.
    let mut body = String::with_capacity(xml.len());
    let mut pos = 0usize;
    let mut objects = 0usize;
    loop {
        let mut search = pos;
        let found = loop {
            match xml[search..].find("<draw:object") {
                Some(rel) => {
                    let o = search + rel;
                    if xml[o..].starts_with("<draw:object-ole") {
                        search = o + 1;
                    } else {
                        break Some(o);
                    }
                }
                None => break None,
            }
        };
        let Some(o) = found else { break };
        let Some(tag_end) = xml[o..].find('>').map(|k| o + k) else { break };
        let close = xml[tag_end..].find("</draw:object>").map(|k| tag_end + k);
        let inner = xml[tag_end..].find("<office:document").map(|k| tag_end + k);
        let (Some(close), Some(inner)) = (close, inner) else {
            body.push_str(&xml[pos..tag_end + 1]);
            pos = tag_end + 1;
            continue;
        };
        if xml.as_bytes()[tag_end - 1] == b'/' || inner > close {
            body.push_str(&xml[pos..tag_end + 1]);
            pos = tag_end + 1;
            continue;
        }
        let Some(doc_end) = matching_document_end(&xml, inner) else { break };
        objects += 1;
        let name = format!("Object {objects}");
        split_flat(&xml[inner..doc_end], &format!("{name}/"), &mut out)?;
        let attrs = strip_href(&xml[o + "<draw:object".len()..tag_end]);
        body.push_str(&xml[pos..o]);
        body.push_str(&format!("<draw:object{attrs} xlink:href=\"./{name}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\">"));
        pos = xml[doc_end..].find("</draw:object>").map_or(doc_end, |k| doc_end + k);
    }
    body.push_str(&xml[pos..]);
    split_flat(&body, "", &mut out)?;
    Ok(out)
}

/// Index just past the </office:document> that closes the one opening at `start`, counting nested documents.
fn matching_document_end(xml: &str, start: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = start;
    while i < xml.len() {
        let open = xml[i..].find("<office:document").map_or(usize::MAX, |k| i + k);
        let shut = i + xml[i..].find("</office:document>")?;
        if open < shut {
            if matches!(xml[open + "<office:document".len()..].chars().next(), Some(' ' | '>' | '\n' | '\t' | '\r')) {
                depth += 1;
            }
            i = open + 1;
        } else {
            depth -= 1;
            i = shut + "</office:document>".len();
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Writes `xml` (one office:document) as content.xml and styles.xml under `prefix`.
fn split_flat(xml: &str, prefix: &str, out: &mut HashMap<String, Vec<u8>>) -> Result<(), DocError> {
    // <office:document\b([^>]*)>
    let mut search = 0usize;
    let attrs = loop {
        let at = xml[search..].find("<office:document").map(|k| search + k).ok_or_else(|| DocError("Not an OpenDocument file".into()))?;
        let after = at + "<office:document".len();
        if xml[after..].chars().next().map_or(false, |c| !(c.is_alphanumeric() || c == '_')) {
            let gt = xml[after..].find('>').map(|k| after + k).ok_or_else(|| DocError("Not an OpenDocument file".into()))?;
            break strip_attr(&xml[after..gt], "office:mimetype");
        }
        search = after;
    };
    let part = |tag: &str| -> String {
        let open = format!("<office:{tag}");
        let Some(a) = xml.find(&open) else { return String::new() };
        let Some(gt) = xml[a..].find('>').map(|k| a + k) else { return String::new() };
        if xml.as_bytes()[gt - 1] == b'/' {
            return xml[a..gt + 1].to_string();
        }
        let close = format!("</office:{tag}>");
        match xml[a..].find(&close) {
            Some(k) => xml[a..a + k + close.len()].to_string(),
            // A flat file cut short: the body to the end, which the reader takes as a damaged part (it showed an empty
            // document before, with no message).
            None if tag == "body" => xml[a..].trim_end_matches("</office:document>").to_string(),
            None => String::new(),
        }
    };
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";
    let fonts = part("font-face-decls");
    let auto = part("automatic-styles");
    out.insert(
        format!("{prefix}content.xml"),
        format!("{head}<office:document-content{attrs}>{}{fonts}{auto}{}</office:document-content>", part("scripts"), part("body")).into_bytes(),
    );
    out.insert(
        format!("{prefix}styles.xml"),
        format!("{head}<office:document-styles{attrs}>{fonts}{}{auto}{}</office:document-styles>", part("styles"), part("master-styles")).into_bytes(),
    );
    Ok(())
}

// ------------------------------------------------------------------ looks (OdtLooks)

/// Widow and orphan control of paragraph properties: on when fo:widows or fo:orphans keeps 2 or more lines, off when
/// both say 0 or 1; None when neither is set.
fn widows_of(p: &Node) -> Option<bool> {
    let n = |a: &str| p.attr(a).and_then(|v| v.trim().parse::<i32>().ok());
    match (n("fo:widows"), n("fo:orphans")) {
        (None, None) => None,
        (w, o) => Some(w.unwrap_or(0) >= 2 || o.unwrap_or(0) >= 2),
    }
}

/// The same page with values a renderer can use (`PageSetup.sane`).
fn sane_page(p: PageSetup) -> PageSetup {
    fn ok(v: f32, d: f32, lo: f32, hi: f32) -> f32 {
        if v.is_nan() || v.is_infinite() {
            d
        } else {
            v.clamp(lo, hi)
        }
    }
    let w = ok(p.w, 595.3, 72.0, 4320.0);
    let h = ok(p.h, 841.9, 72.0, 4320.0);
    let (mut l, mut r) = (ok(p.left, 72.0, 0.0, w), ok(p.right, 72.0, 0.0, w));
    if w - l - r < 72.0 {
        let k = ((w - 72.0) / (l + r).max(1.0)).clamp(0.0, 1.0);
        l *= k;
        r *= k;
    }
    let (mut t, mut b) = (ok(p.top, 72.0, 0.0, h), ok(p.bottom, 72.0, 0.0, h));
    if h - t - b < 72.0 {
        let k = ((h - 72.0) / (t + b).max(1.0)).clamp(0.0, 1.0);
        t *= k;
        b *= k;
    }
    let cols = p.cols.clamp(1, 4);
    let gap = ok(p.col_gap, 36.0, 0.0, (w - l - r) / 3.0);
    PageSetup { w, h, left: l, right: r, top: t, bottom: b, cols, col_gap: gap, line_numbers: p.line_numbers, line_step: p.line_step, line_restart: p.line_restart, color: p.color }
}

/// Reads the looks of an OpenDocument text: the default paragraph style, named and automatic paragraph styles
/// along their parent chain (font through the font-face declarations, size in points or percent of the parent,
/// colour, weight, slant, margins, line height, alignment, a bottom border) and the page layout of the
/// Standard master page.
struct OdtLooks {
    faces: HashMap<String, String>,
    by_name: HashMap<String, Node>,
    order: Vec<String>,
    base: Look,
    page: PageSetup,
    /// The page of each master page, by its name.
    masters: HashMap<String, PageSetup>,
    cache: std::cell::RefCell<HashMap<String, Look>>,
}

impl OdtLooks {
    fn new(styles: Option<&Node>, content: &Node) -> OdtLooks {
        let roots: Vec<&Node> = styles.into_iter().chain([content]).collect();
        let mut faces: HashMap<String, String> = HashMap::new();
        for r in &roots {
            for f in r.all("style:font-face") {
                if let Some(n) = f.attr("style:name") {
                    let fam = f.attr("svg:font-family").unwrap_or(n).trim_matches(|c| c == '\'' || c == '"');
                    faces.insert(n.to_string(), if fam.is_empty() { n.to_string() } else { fam.to_string() });
                }
            }
        }
        let mut by_name: HashMap<String, Node> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        for r in &roots {
            for s in r.all("style:style") {
                if s.attr("style:family") == Some("paragraph") {
                    if let Some(n) = s.attr("style:name") {
                        if !by_name.contains_key(n) {
                            order.push(n.to_string());
                        }
                        by_name.insert(n.to_string(), s.clone());
                    }
                }
            }
        }
        let mut looks = OdtLooks { faces, by_name, order, base: Look::default(), page: PageSetup::default(), masters: HashMap::new(), cache: Default::default() };
        let default_style = roots.iter().find_map(|r| r.all("style:default-style").into_iter().find(|s| s.attr("style:family") == Some("paragraph")));
        looks.base = looks.apply(Look { font: "Liberation Serif".into(), size_pt: 12.0, after: 0.0, line: 1.0, ..Look::default() }, default_style);
        let masters: Vec<&Node> = roots.iter().flat_map(|r| r.all("style:master-page")).collect();
        let layouts: Vec<&Node> = roots.iter().flat_map(|r| r.all("style:page-layout")).collect();
        let of = |master: Option<&&Node>| Self::page_layout(&layouts, master.and_then(|m| m.attr("style:page-layout-name")));
        looks.page = of(masters.iter().find(|m| m.attr("style:name") == Some("Standard")).or_else(|| masters.first()));
        for m in &masters {
            // A master for one page only (a title page) gives the page to the next one.
            let next = m.attr("style:next-style-name").and_then(|n| masters.iter().find(|k| k.attr("style:name") == Some(n)));
            if let Some(n) = m.attr("style:name") {
                looks.masters.insert(n.to_string(), of(next.or(Some(m))));
            }
        }
        looks
    }

    fn page_layout(layouts: &[&Node], name: Option<&str>) -> PageSetup {
        let props = layouts.iter().find(|l| l.attr("style:name") == name).and_then(|l| l.child("style:page-layout-properties"));
        let d = PageSetup::default();
        let cols_node = props.and_then(|p| p.child("style:columns"));
        sane_page(PageSetup {
            w: pt(props.and_then(|p| p.attr("fo:page-width"))).unwrap_or(d.w),
            h: pt(props.and_then(|p| p.attr("fo:page-height"))).unwrap_or(d.h),
            left: pt(props.and_then(|p| p.attr("fo:margin-left"))).unwrap_or(d.left),
            right: pt(props.and_then(|p| p.attr("fo:margin-right"))).unwrap_or(d.right),
            top: pt(props.and_then(|p| p.attr("fo:margin-top"))).unwrap_or(d.top),
            bottom: pt(props.and_then(|p| p.attr("fo:margin-bottom"))).unwrap_or(d.bottom),
            cols: cols_node.and_then(|c| c.attr("fo:column-count")).and_then(|v| v.parse::<i32>().ok()).map(|v| v.clamp(1, 4)).unwrap_or(1),
            col_gap: pt(cols_node.and_then(|c| c.attr("fo:column-gap"))).unwrap_or(d.col_gap),
            line_numbers: false,
            line_step: 1,
            line_restart: true,
            color: Self::color(props.and_then(|p| p.attr("fo:background-color"))).unwrap_or(0),
        })
    }

    fn color(v: Option<&str>) -> Option<i32> {
        let v = v?;
        if v.starts_with('#') && v.len() == 7 {
            i64::from_str_radix(&v[1..], 16).ok().map(|x| (0xFF000000i64 | x) as i32)
        } else {
            None
        }
    }

    fn apply(&self, l0: Look, st: Option<&Node>) -> Look {
        let Some(st) = st else { return l0 };
        let mut l = l0;
        if let Some(t) = st.child("style:text-properties") {
            let font = t
                .attr("style:font-name")
                .map(|n| self.faces.get(n).cloned().unwrap_or_else(|| n.to_string()))
                .or_else(|| t.attr("fo:font-family").map(|f| f.trim_matches(|c| c == '\'' || c == '"').to_string()));
            if let Some(f) = font {
                l.font = f;
            }
            if let Some(v) = t.attr("fo:font-size") {
                let size = if let Some(p) = v.strip_suffix('%') {
                    p.parse::<f32>().ok().map(|x| l.size_pt * x / 100.0)
                } else {
                    pt(Some(v))
                };
                if let Some(s) = size {
                    l.size_pt = s;
                }
            }
            if let Some(c) = Self::color(t.attr("fo:color")) {
                l.color = c;
            }
            if let Some(w) = t.attr("fo:font-weight") {
                l.bold = w == "bold" || w.parse::<i32>().unwrap_or(0) >= 600;
            }
            if let Some(s) = t.attr("fo:font-style") {
                l.italic = s == "italic" || s == "oblique";
            }
        }
        if let Some(p) = st.child("style:paragraph-properties") {
            if let Some(v) = pt(p.attr("fo:margin-top")) {
                l.before = v;
            }
            if let Some(v) = pt(p.attr("fo:margin-bottom")) {
                l.after = v;
            }
            if let Some(v) = p.attr("fo:line-height") {
                if let Some(pct) = v.strip_suffix('%').and_then(|x| x.parse::<f32>().ok()) {
                    l.line = (pct / 100.0).clamp(0.8, 3.0);
                }
            }
            if let Some(a) = p.attr("fo:text-align") {
                l.align = match a {
                    "center" => 1,
                    "end" | "right" => 2,
                    "justify" => 3,
                    _ => 0,
                };
            }
            if let Some(b) = p.attr("fo:border-bottom") {
                l.rule_below = if b == "none" { 0 } else { Self::color(b.split(' ').next_back()).unwrap_or(0xFF000000u32 as i32) };
            }
            if let Some(c) = p.attr("style:contextual-spacing") {
                l.contextual = c == "true";
            }
            if let Some(v) = p.attr("fo:keep-with-next") {
                l.keep_next = v == "always";
            }
            if let Some(v) = p.attr("text:number-lines") {
                l.no_line_numbers = v == "false";
            }
            if let Some(v) = p.attr("fo:keep-together") {
                l.keep_lines = v == "always";
            }
            if let Some(v) = widows_of(p) {
                l.widow = v;
            }
        }
        l
    }

    fn look(&self, name: Option<&str>) -> Look {
        let Some(key) = name else {
            return if self.by_name.contains_key("Standard") { self.look(Some("Standard")) } else { self.base.clone() };
        };
        if let Some(l) = self.cache.borrow().get(key) {
            return l.clone();
        }
        let mut chain: Vec<&Node> = Vec::new();
        let mut cur = self.by_name.get(key);
        while let Some(st) = cur {
            if chain.len() >= 20 {
                break;
            }
            chain.insert(0, st);
            cur = st.attr("style:parent-style-name").and_then(|p| self.by_name.get(p));
        }
        let mut l = self.base.clone();
        for st in chain {
            l = self.apply(l, Some(st));
        }
        self.cache.borrow_mut().insert(key.to_string(), l.clone());
        l
    }

    /// The left indent and first-line indent (points) of a paragraph style, from it or the nearest parent that sets them.
    fn indents(&self, name: Option<&str>) -> (f32, f32) {
        let (mut left, mut first) = (None, None);
        let mut cur = name.and_then(|n| self.by_name.get(n));
        let mut guard = 0;
        while let Some(st) = cur {
            if guard >= 20 || (left.is_some() && first.is_some()) {
                break;
            }
            guard += 1;
            if let Some(pp) = st.child("style:paragraph-properties") {
                if left.is_none() {
                    left = pt(pp.attr("fo:margin-left"));
                }
                if first.is_none() {
                    first = pt(pp.attr("fo:text-indent"));
                }
            }
            cur = st.attr("style:parent-style-name").and_then(|p| self.by_name.get(p));
        }
        (left.unwrap_or(0.0).clamp(0.0, 400.0), first.unwrap_or(0.0).clamp(-200.0, 400.0))
    }

    /// True when the style (or a parent) starts a new page.
    fn breaks_before(&self, name: Option<&str>) -> bool {
        let mut cur = name.and_then(|n| self.by_name.get(n));
        let mut guard = 0;
        while let Some(st) = cur {
            if guard >= 20 {
                break;
            }
            guard += 1;
            if let Some(b) = st.child("style:paragraph-properties").and_then(|pp| pp.attr("fo:break-before")) {
                return b == "page";
            }
            cur = st.attr("style:parent-style-name").and_then(|p| self.by_name.get(p));
        }
        false
    }

    fn looks(&self) -> Looks {
        let named = |names: &[&str]| names.iter().find(|n| self.by_name.contains_key(**n)).map(|n| self.look(Some(n)));
        let default = Looks::default_looks();
        let dflt = |s: PStyle| default.style(s).cloned().unwrap_or_default();
        let by_style = vec![
            (PStyle::Body, named(&["Standard", "Text_20_body"]).unwrap_or_else(|| self.base.clone())),
            (PStyle::Title, named(&["Title"]).unwrap_or_else(|| dflt(PStyle::Title))),
            (PStyle::H1, named(&["Heading_20_1"]).unwrap_or_else(|| dflt(PStyle::H1))),
            (PStyle::H2, named(&["Heading_20_2"]).unwrap_or_else(|| dflt(PStyle::H2))),
            (PStyle::H3, named(&["Heading_20_3"]).unwrap_or_else(|| dflt(PStyle::H3))),
            (PStyle::Quote, named(&["Quotations", "Quote"]).unwrap_or_else(|| dflt(PStyle::Quote))),
            (PStyle::Subtitle, named(&["Subtitle"]).unwrap_or_else(|| dflt(PStyle::Subtitle))),
            (PStyle::H4, named(&["Heading_20_4"]).unwrap_or_else(|| dflt(PStyle::H4))),
            (PStyle::H5, named(&["Heading_20_5"]).unwrap_or_else(|| dflt(PStyle::H5))),
            (PStyle::H6, named(&["Heading_20_6"]).unwrap_or_else(|| dflt(PStyle::H6))),
            (PStyle::Code, named(&["Preformatted_20_Text", "Source_20_Text"]).unwrap_or_else(|| dflt(PStyle::Code))),
            (PStyle::Bullet, named(&["List_20_Bullet", "List_20_Paragraph", "List"]).or_else(|| named(&["Standard"])).unwrap_or_else(|| self.base.clone())),
            (PStyle::Number, named(&["List_20_Number", "Numbering_20_1", "List_20_Paragraph", "List"]).or_else(|| named(&["Standard"])).unwrap_or_else(|| self.base.clone())),
        ];
        let by_id = self.order.iter().map(|n| (n.clone(), self.look(Some(n)))).collect();
        Looks { by_style, by_id, page: self.page.clone(), bullets: Vec::new() }
    }
}

// ------------------------------------------------------------------ reading

/// Run formatting from a text style.
#[derive(Clone, Default)]
struct F {
    b: bool,
    i: bool,
    u: bool,
    size: f32,
    color: i32,
    font: Option<String>,
    s: bool,
    hl: i32,
    va: i32,
    link: Option<String>,
    u_style: i32,
    spacing: f32,
    small_caps: bool,
    ds: bool,
    caps: bool,
    /// Hidden text (`text:display="none"`), when the style says it.
    hidden: Option<bool>,
}

impl F {
    fn run(&self, t: String) -> Run {
        Run {
            text: t,
            b: self.b,
            i: self.i,
            u: self.u,
            size: self.size,
            color: self.color,
            font: self.font.clone(),
            strike: self.s,
            hl: self.hl,
            va: self.va,
            link: self.link.clone(),
            rev: 0,
            by: None,
            math: None,
        control: None,
            u_style: self.u_style,
            spacing: self.spacing,
            small_caps: self.small_caps,
            double_strike: self.ds,
            caps: self.caps,
            hidden: self.hidden == Some(true),
        }
    }

    /// A nested span: its own settings win, the outer ones fill the rest.
    fn with(&self, o: &F) -> F {
        F {
            b: self.b || o.b,
            i: self.i || o.i,
            u: self.u || o.u,
            size: if o.size > 0.0 { o.size } else { self.size },
            color: if o.color != 0 { o.color } else { self.color },
            font: o.font.clone().or_else(|| self.font.clone()),
            s: self.s || o.s,
            hl: if o.hl != 0 { o.hl } else { self.hl },
            va: if o.va != 0 { o.va } else { self.va },
            link: o.link.clone().or_else(|| self.link.clone()),
            u_style: if o.u { o.u_style } else { self.u_style },
            spacing: if o.spacing != 0.0 { o.spacing } else { self.spacing },
            small_caps: self.small_caps || o.small_caps,
            ds: self.ds || o.ds,
            caps: self.caps || o.caps,
            hidden: o.hidden.or(self.hidden),
        }
    }
}

/// Rejects tracked changes in the body: text between the change-start and change-end of an insertion goes, and
/// the text of a deletion comes back where its text:change mark is. `regions` is (id, is-deletion, deleted text).
fn reject_regions(root: &mut Node, regions: &[(String, bool, String)]) {
    let kind: HashMap<&str, bool> = regions.iter().map(|(id, del, _)| (id.as_str(), *del)).collect();
    let deleted: HashMap<&str, &str> = regions.iter().filter(|(_, del, _)| *del).map(|(id, _, t)| (id.as_str(), t.as_str())).collect();
    fn walk(n: &mut Node, skipping: &mut Option<String>, kind: &HashMap<&str, bool>, deleted: &HashMap<&str, &str>) {
        let order = std::mem::take(&mut n.order);
        let mut children: Vec<Option<Node>> = std::mem::take(&mut n.children).into_iter().map(Some).collect();
        let mut out_children: Vec<Node> = Vec::new();
        let mut out_order: Vec<Item> = Vec::new();
        for item in order {
            match item {
                Item::Text(t) => {
                    if skipping.is_none() {
                        out_order.push(Item::Text(t));
                    }
                }
                Item::Child(i) => {
                    let Some(mut c) = children.get_mut(i).and_then(Option::take) else { continue };
                    let id = c.attr("text:change-id").map(|v| v.to_string());
                    match (c.name.as_str(), id.as_deref()) {
                        ("text:change-start", Some(id)) if kind.get(id) == Some(&false) => *skipping = Some(id.to_string()),
                        ("text:change-end", Some(id)) if skipping.as_deref() == Some(id) => *skipping = None,
                        ("text:change", Some(id)) if kind.get(id) == Some(&true) => {
                            if skipping.is_none() {
                                out_order.push(Item::Text(deleted.get(id).copied().unwrap_or("").to_string()));
                            }
                        }
                        ("text:tracked-changes", _) => {}
                        _ => {
                            walk(&mut c, skipping, kind, deleted);
                            out_order.push(Item::Child(out_children.len()));
                            out_children.push(c);
                        }
                    }
                }
            }
        }
        // n.text is the concatenation of its direct text; rebuild it from what is left.
        n.text = out_order.iter().filter_map(|it| if let Item::Text(t) = it { Some(t.as_str()) } else { None }).collect();
        n.children = out_children;
        n.order = out_order;
    }
    fn find_text<'a>(n: &'a mut Node) -> Option<&'a mut Node> {
        for c in &mut n.children {
            if c.name == "office:text" {
                return Some(c);
            }
            if let Some(found) = find_text(c) {
                return Some(found);
            }
        }
        None
    }
    let mut skipping: Option<String> = None;
    if let Some(body) = find_text(root) {
        walk(body, &mut skipping, &kind, &deleted);
    }
}

/// Text between an annotation named `name` and its office:annotation-end in paragraph `p` (the commented words).
fn quote_of(p: &Node, name: &str) -> String {
    fn walk(n: &Node, name: &str, on: &mut bool, sb: &mut String) {
        for item in &n.order {
            match item {
                Item::Text(t) => {
                    if *on {
                        sb.push_str(t);
                    }
                }
                Item::Child(i) => {
                    let c = &n.children[*i];
                    match c.name.as_str() {
                        "office:annotation" if c.attr("office:name") == Some(name) => *on = true,
                        "office:annotation-end" if c.attr("office:name") == Some(name) => *on = false,
                        "office:annotation" | "text:note" => {}
                        _ => walk(c, name, on, sb),
                    }
                }
            }
        }
    }
    let (mut on, mut sb) = (false, String::new());
    walk(p, name, &mut on, &mut sb);
    kt::trim(&sb).to_string()
}

struct Pending {
    author: String,
    date: String,
    text: String,
    name: Option<String>,
    /// Writer's reply: the name of the annotation it answers (loext:parent-name), and loext:resolved.
    parent: Option<String>,
    done: bool,
}

impl Pending {
    /// A comment as the annotation holds it. Kept out of `Reader::inline`, which calls itself once for each level of nested
    /// spans, so that its stack frame stays small.
    #[inline(never)]
    fn of(c: &Node) -> Pending {
        Pending {
            author: c.child("dc:creator").map(ptext).unwrap_or_default(),
            date: c.child("dc:date").map(ptext).unwrap_or_default(),
            text: kt::trim(&c.kids("text:p").map(ptext).collect::<Vec<_>>().join("\n")).to_string(),
            name: c.attr("office:name").map(|v| v.to_string()),
            parent: c.attr("loext:parent-name").map(|v| v.to_string()),
            done: c.attr("loext:resolved") == Some("true"),
        }
    }
}

/// What a paragraph's picture frame holds: nothing, a picture, or bytes whose header Rust cannot read.
enum Img {
    None,
    Some(Image),
    Unreadable,
}

struct Reader<'a> {
    z: &'a HashMap<String, Vec<u8>>,
    fmt: HashMap<String, F>,
    align_of: HashMap<String, i32>,
    col_width: HashMap<String, f32>,
    cell_lines: HashMap<String, bool>,
    graphic_props: HashMap<String, Node>,
    cell_props: HashMap<String, Node>,
    para_props: HashMap<String, Node>,
    style_display: HashMap<String, String>,
    style_master: HashMap<String, String>,
    parent_of: HashMap<String, String>,
    numbered_lists: HashSet<String>,
    looks: OdtLooks,
    paras: Vec<Para>,
    notes: Vec<String>,
    comments: Vec<Comment>,
    bookmarks: Vec<Bookmark>,
    pending: Vec<Pending>,          // comments met in the paragraph being read
    pending_bookmarks: Vec<String>, // bookmarks met in the paragraph being read
    orphan_bookmarks: Vec<String>,  // bookmarks between blocks: they belong to the next block
    para_master: HashMap<usize, String>, // master page named by a paragraph's style, if any
    /// The page of the last master page that was named.
    page_now: Option<PageSetup>,
    /// Inside a hidden section.
    concealed: bool,
    section_ends: Vec<usize>,       // paras.len() at the end of each top-level text:section
    list_depth: i32,
    /// The text:start-value of the list item being read: its first numbered paragraph takes it.
    item_start: Option<i32>,
    endnotes: Vec<String>,
    /// Each comment's own name and the name of the comment it answers, in the order of `comments`.
    comment_names: Vec<(Option<String>, Option<String>)>,
}

impl<'a> Reader<'a> {
    /// Automatic styles (P1, T2…) inherit from named ones ("Title", "Heading_20_1", "Quotations"): follow the parents.
    fn lineage(&self, sn: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut cur: Option<&str> = Some(sn);
        while let Some(c) = cur {
            if out.len() >= 12 {
                break;
            }
            out.push(c.to_string());
            cur = self.parent_of.get(c).map(|s| s.as_str());
        }
        out
    }

    /// A graphic / table-cell property of a style or its nearest parent that sets it.
    fn prop_attr(&self, props: &HashMap<String, Node>, style_name: Option<&str>, attr: &str) -> Option<String> {
        let sn = style_name?;
        self.lineage(sn).iter().find_map(|n| props.get(n).and_then(|p| p.attr(attr)).map(|v| v.to_string()))
    }

    fn graphic_attr(&self, style_name: Option<&str>, attr: &str) -> Option<String> {
        self.prop_attr(&self.graphic_props, style_name, attr)
    }

    fn cell_attr(&self, style_name: Option<&str>, attr: &str) -> Option<String> {
        self.prop_attr(&self.cell_props, style_name, attr)
    }

    /// The custom style id a paragraph style chain names (our writer's "VofficeCustom_…" marker), or None.
    fn custom_id_of(&self, sn: &str) -> Option<String> {
        let found = self.lineage(sn).into_iter().find(|n| n.starts_with("VofficeCustom_"))?;
        let name = self.style_display.get(&found).cloned().unwrap_or_else(|| found["VofficeCustom_".len()..].replace("_20_", " "));
        Some(format!("{CUSTOM_PREFIX}{name}"))
    }

    fn attach_bookmarks(&mut self, names: &[String], para: Option<usize>) {
        let Some(para) = para else { return };
        for n in names {
            if !kt::blank(n) && !self.bookmarks.iter().any(|b| b.name.eq_ignore_ascii_case(n)) {
                self.bookmarks.push(Bookmark { name: n.clone(), para: Some(para) });
            }
        }
    }

    /// A footnote or endnote: its mark in the text, its body in the notes. Kept out of `inline`, which calls itself once for each
    /// level of nested spans, so that its stack frame stays small.
    #[inline(never)]
    fn note(&mut self, c: &Node, f: &F, out: &mut Vec<Run>) {
        let body = c
            .child("text:note-body")
            .map(|b| kt::trim(&b.all("text:p").iter().map(|p| ptext(p)).collect::<Vec<_>>().join("\n")).to_string())
            .unwrap_or_default();
        if c.attr("text:note-class") == Some("endnote") {
            self.endnotes.push(body);
            out.push(f.run(endnotes::sup(self.endnotes.len())));
        } else {
            self.notes.push(body);
            out.push(f.run(notes::sup(self.notes.len())));
        }
    }

    fn inline(&mut self, n: &Node, f: &F, out: &mut Vec<Run>) {
        for item in &n.order {
            match item {
                Item::Text(t) => {
                    if !t.is_empty() {
                        out.push(f.run(t.clone()));
                    }
                }
                Item::Child(i) => {
                    let c = &n.children[*i];
                    match c.name.as_str() {
                        "office:annotation" => self.pending.push(Pending::of(c)),
                        "text:note" => self.note(c, f, out),
                        "text:span" => {
                            let sf = c.attr("text:style-name").and_then(|sn| self.fmt.get(sn));
                            let merged = sf.map(|sf| f.with(sf));
                            self.inline(c, merged.as_ref().unwrap_or(f), out);
                        }
                        "text:a" => {
                            let mut lf = f.clone();
                            lf.link = c.attr("xlink:href").map(|v| v.to_string());
                            self.inline(c, &lf, out);
                        }
                        "text:s" => out.push(f.run(" ".repeat(spaces(c)))),
                        "text:tab" => out.push(f.run("\t".into())),
                        "text:line-break" => out.push(f.run("\n".into())),
                        "text:bookmark" | "text:bookmark-start" => {
                            if let Some(name) = c.attr("text:name") {
                                if !self.pending_bookmarks.iter().any(|b| b == name) {
                                    self.pending_bookmarks.push(name.to_string());
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    fn image_from(&self, fr: &Node) -> Img {
        let Some(href) = fr.child("draw:image").and_then(|im| im.attr("xlink:href")) else { return Img::None };
        let Some(bytes) = self.z.get(href.strip_prefix("./").unwrap_or(href)) else { return Img::None };
        let frame_w = pt(fr.attr("svg:width"));
        let frame_h = pt(fr.attr("svg:height"));
        let frac = frame_w.map(|w| (w / self.page_now.as_ref().unwrap_or(&self.looks.page).text_width().max(1.0)).clamp(0.1, 1.0)).unwrap_or(0.6);
        let Some(mut img) = Image::from_raw(bytes.clone(), frac) else { return Img::Unreadable };
        let gs = fr.attr("draw:style-name");
        // Crop: fo:clip="rect(top right bottom left)", in percent of the picture or as lengths cropped off each side.
        if let Some(clip) = self.graphic_attr(gs, "fo:clip").or_else(|| fr.attr("fo:clip").map(|v| v.to_string())) {
            let inner = clip.split('(').nth(1).unwrap_or("").split(')').next().unwrap_or("");
            let parts: Vec<&str> = inner.split(|c: char| c.is_whitespace() || c == ',').filter(|p| !p.is_empty()).collect();
            if parts.len() == 4 {
                let amount = |s: &str, frame: Option<f32>, other: &str| -> f32 {
                    if let Some(p) = s.strip_suffix('%') {
                        return p.parse::<f32>().unwrap_or(0.0) / 100.0;
                    }
                    let Some(len) = pt(Some(s)) else { return 0.0 };
                    // The frame holds what is left after cropping, so the whole side is frame + both crops.
                    let whole = frame.unwrap_or(0.0) + len + pt(Some(other)).unwrap_or(0.0);
                    if whole > 0.0 {
                        len / whole
                    } else {
                        0.0
                    }
                };
                img.crop_t = amount(parts[0], frame_h, parts[2]).clamp(0.0, 0.9);
                img.crop_b = amount(parts[2], frame_h, parts[0]).clamp(0.0, 0.9);
                img.crop_r = amount(parts[1], frame_w, parts[3]).clamp(0.0, 0.9);
                img.crop_l = amount(parts[3], frame_w, parts[1]).clamp(0.0, 0.9);
            }
        }
        // Rotation: draw:transform="rotate(angle)"; ODF angles are radians, a larger value is read as degrees.
        if let Some(t) = fr.attr("draw:transform") {
            if let Some(a) = rotate_angle(t) {
                let deg = if a.abs() <= 6.3 { (a as f64).to_degrees() as f32 } else { a };
                img.rotation = ((kt::round(deg) % 360) + 360) % 360;
            }
        }
        // Wrap: style:wrap names the side the text runs on, so "left" is a picture floated right.
        img.wrap = match self.graphic_attr(gs, "style:wrap").as_deref() {
            Some("run-through") => {
                if self.graphic_attr(gs, "style:run-through").as_deref() == Some("background") {
                    3
                } else {
                    4
                }
            }
            Some("left") => 2,
            Some("right") => 1,
            Some("parallel" | "dynamic" | "biggest") => {
                if self.graphic_attr(gs, "style:horizontal-pos").as_deref() == Some("right") {
                    2
                } else {
                    1
                }
            }
            _ => {
                if matches!(fr.attr("text:anchor-type"), Some("paragraph" | "page")) {
                    match self.graphic_attr(gs, "style:horizontal-pos").as_deref() {
                        Some("left") => 1,
                        Some("right") => 2,
                        _ => 0,
                    }
                } else {
                    0
                }
            }
        };
        if fr.attr("text:anchor-type") == Some("as-char") && (1..=2).contains(&img.wrap) {
            img.wrap = 0; // inline pictures do not float
        }
        Img::Some(img)
    }

    fn image_in(&self, p: &Node, include_self: bool) -> Img {
        let mut all: Vec<&Node> = Vec::new();
        if include_self {
            all.push(p);
        }
        descendants(p, &mut all);
        match all.iter().find(|n| n.name == "draw:frame" && n.child("draw:image").is_some()) {
            Some(fr) => self.image_from(fr),
            None => Img::None,
        }
    }

    /// Text boxes / shapes in a paragraph (a frame holding a picture is a picture, not a text box).
    fn text_boxes_in(&self, p: &Node, include_self: bool) -> Vec<TextBox> {
        let mut all: Vec<&Node> = Vec::new();
        if include_self {
            all.push(p);
        }
        descendants(p, &mut all);
        let mut out = Vec::new();
        for sh in all {
            if !matches!(sh.name.as_str(), "draw:frame" | "draw:rect" | "draw:ellipse" | "draw:line" | "draw:custom-shape") {
                continue;
            }
            if sh.child("draw:image").is_some() {
                continue;
            }
            let tb = sh.child("draw:text-box");
            if sh.name == "draw:frame" && tb.is_none() {
                continue;
            }
            let gs = sh.attr("draw:style-name");
            let geom = sh.child("draw:enhanced-geometry").and_then(|g| g.attr("draw:type"));
            let shape = if sh.name == "draw:line" || geom == Some("line") {
                3
            } else if sh.name == "draw:ellipse" || geom == Some("ellipse") {
                2
            } else if pt(self.graphic_attr(gs, "draw:corner-radius").as_deref()).unwrap_or(0.0) > 0.0 || geom == Some("round-rectangle") {
                1
            } else {
                0
            };
            let host = tb.unwrap_or(sh);
            let mut inner: Vec<&Node> = Vec::new();
            descendants(host, &mut inner);
            let text = inner
                .iter()
                .filter(|n| n.name == "text:p" || n.name == "text:h")
                .map(|n| ptext(n))
                .collect::<Vec<_>>()
                .join("\n")
                .trim_matches('\n')
                .to_string();
            let fill = if self.graphic_attr(gs, "draw:fill").as_deref() == Some("none") {
                0
            } else {
                hex_color(self.graphic_attr(gs, "draw:fill-color").as_deref().or_else(|| sh.attr("draw:fill-color")))
            };
            if !kt::blank(&text) || shape == 3 || fill != 0 {
                out.push(TextBox { text, shape, fill });
            }
        }
        out
    }
}

/// The angle of `rotate(angle)` in a draw:transform, as Kotlin's regex reads it.
fn rotate_angle(t: &str) -> Option<f32> {
    let at = t.find("rotate(")? + "rotate(".len();
    let rest = t[at..].trim_start();
    let end = rest.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-')).unwrap_or(rest.len());
    rest[..end].parse().ok()
}

impl<'a> Reader<'a> {
    fn block(&mut self, n: &Node, list: Option<&str>, top: bool) {
        for c in &n.children {
            match c.name.as_str() {
                "text:h" | "text:p" => self.paragraph(c, list),
                "text:bookmark" | "text:bookmark-start" => {
                    if let Some(name) = c.attr("text:name") {
                        if !self.orphan_bookmarks.iter().any(|b| b == name) {
                            self.orphan_bookmarks.push(name.to_string());
                        }
                    }
                }
                "draw:frame" | "draw:rect" | "draw:ellipse" | "draw:line" | "draw:custom-shape" => self.shape_block(c),
                "text:list" => {
                    let nested = list.is_some();
                    if nested {
                        self.list_depth += 1;
                    }
                    let inner = c.attr("text:style-name").or(list).unwrap_or("");
                    self.block(c, Some(inner), false);
                    if nested {
                        self.list_depth -= 1;
                    }
                }
                "text:list-item" | "text:list-header" => {
                    self.item_start = c.attr("text:start-value").and_then(|v| v.trim().parse::<i32>().ok()).filter(|&n| n > 0);
                    self.block(c, list, false);
                    self.item_start = None;
                }
                "table:table" => self.table(c),
                "text:section" => {
                    let outer = self.concealed;
                    self.concealed |= c.attr("text:display") == Some("none") || c.attr("text:is-hidden") == Some("true");
                    self.block(c, list, false);
                    self.concealed = outer;
                    if top {
                        self.section_ends.push(self.paras.len());
                    }
                }
                "text:index-body" | "text:table-of-content" => self.block(c, list, false),
                _ => {}
            }
        }
    }

    /// A shape standing between paragraphs (anchored to the page or a paragraph). Its own function, so that the frame of
    /// [Self::block], which calls itself once for each level of lists and sections, stays small.
    #[inline(never)]
    fn shape_block(&mut self, c: &Node) {
        let mut created: Vec<Para> = Vec::new();
        if let Img::Some(im) = self.image_in(c, true) {
            let mut p = Para::default();
            p.image = Some(im);
            created.push(p);
        }
        for tb in self.text_boxes_in(c, true) {
            let mut p = Para::default();
            p.text_box = Some(tb);
            created.push(p);
        }
        let first = if created.is_empty() { None } else { Some(self.paras.len()) };
        self.paras.extend(created);
        let orphans = std::mem::take(&mut self.orphan_bookmarks);
        self.attach_bookmarks(&orphans, first);
    }

    fn paragraph(&mut self, c: &Node, list: Option<&str>) {
        let sn = c.attr("text:style-name").unwrap_or("");
        // A paragraph that names a master page starts a page of that kind.
        let master = self.lineage(sn).iter().find_map(|n| self.style_master.get(n).cloned());
        if let Some(p) = master.as_ref().and_then(|m| self.looks.masters.get(m)) {
            self.page_now = Some(p.clone());
        }
        let names: Vec<String> = self.lineage(sn).iter().map(|n| n.replace("_20_", " ").to_lowercase()).collect();
        let any = |pred: &dyn Fn(&str) -> bool| names.iter().any(|n| pred(n));
        let style = if c.name == "text:h" {
            match c.attr("text:outline-level").and_then(|v| v.parse::<i32>().ok()).unwrap_or(1).clamp(1, 6) {
                1 => PStyle::H1,
                2 => PStyle::H2,
                3 => PStyle::H3,
                4 => PStyle::H4,
                5 => PStyle::H5,
                _ => PStyle::H6,
            }
        } else if any(&|n| n == "title") {
            PStyle::Title
        } else if any(&|n| n == "subtitle") {
            PStyle::Subtitle
        } else if any(&|n| n == "preformatted text" || n == "source text") {
            PStyle::Code
        } else if any(&|n| n == "heading 1") {
            PStyle::H1
        } else if any(&|n| n == "heading 2") {
            PStyle::H2
        } else if any(&|n| n == "heading 3") {
            PStyle::H3
        } else if any(&|n| n == "heading 4") {
            PStyle::H4
        } else if any(&|n| n == "heading 5") {
            PStyle::H5
        } else if any(&|n| n == "heading 6") {
            PStyle::H6
        } else if any(&|n| n.starts_with("heading ")) {
            PStyle::H4
        } else if any(&|n| n.contains("quot")) {
            PStyle::Quote
        } else if let Some(l) = list {
            if self.numbered_lists.contains(l) {
                PStyle::Number
            } else {
                PStyle::Bullet
            }
        } else {
            PStyle::Body
        };
        self.pending = Vec::new();
        self.pending_bookmarks = Vec::new();
        let mut runs = Vec::new();
        // Hidden as a whole: by its style, by its section, or by a field whose condition was true when the file was saved.
        let hidden = self.concealed
            || self.lineage(sn).iter().find_map(|n| self.fmt.get(n).and_then(|f| f.hidden)) == Some(true)
            || c.all("text:hidden-paragraph").iter().any(|h| h.attr("text:is-hidden") == Some("true"));
        self.inline(c, &F { hidden: hidden.then_some(true), ..F::default() }, &mut runs); // the paragraph's own weight and slant are part of its look
        let here = std::mem::take(&mut self.pending);
        let marks_here = std::mem::take(&mut self.pending_bookmarks);
        let img = self.image_in(c, false);
        let boxes = self.text_boxes_in(c, false);
        let text_blank = !runs.iter().any(|r| !kt::blank(&r.text));
        let mut created: Vec<Para> = Vec::new();
        let make_text_para = |reader: &Reader, runs: Vec<Run>| -> Para {
            let mut p = Para::new(style, runs::norm(runs));
            // A custom style or a caption keeps its own id, so its look and kind survive; other styles keep the file's name.
            p.hidden = hidden;
            p.style_id = reader.custom_id_of(sn).or_else(|| {
                if reader.lineage(sn).iter().any(|n| n == CAPTION_ID) {
                    Some(CAPTION_ID.to_string())
                } else if sn.is_empty() {
                    None
                } else {
                    Some(sn.to_string())
                }
            });
            p.align = reader
                .lineage(sn)
                .iter()
                .find_map(|n| reader.align_of.get(n).copied())
                .or_else(|| {
                    let a = reader.looks.look(if sn.is_empty() { None } else { Some(sn) }).align;
                    if a >= 0 {
                        Some(a)
                    } else {
                        None
                    }
                })
                .unwrap_or(0);
            if reader.looks.breaks_before(Some(sn)) && !reader.paras.is_empty() {
                p.page_break = true;
            }
            if reader.lineage(sn).iter().any(|n| reader.para_props.get(n).map_or(false, |pp| pp.child("style:drop-cap").is_some())) {
                p.drop_cap = true;
            }
            if list.is_none() {
                let (l, f) = reader.looks.indents(Some(sn));
                p.indent = l;
                p.first_line = f;
            } else if style == PStyle::Bullet || style == PStyle::Number {
                p.level = reader.list_depth.clamp(0, lists::MAX);
            }
            p
        };
        let take_start = |reader: &mut Reader, p: &mut Para| {
            if p.style == PStyle::Number {
                p.start = reader.item_start.take().unwrap_or(0);
            }
        };
        match &img {
            Img::Some(im) if text_blank && boxes.is_empty() && !im.ready() => {
                // The platform may still leave this picture out; the stand-in keeps the paragraph then.
                let mut p = make_text_para(self, Vec::new());
                p.stand_in = true;
                created.push(p);
            }
            Img::Some(_) => {
                if !text_blank {
                    let mut p = make_text_para(self, runs);
                    take_start(self, &mut p);
                    created.push(p);
                }
            }
            Img::None | Img::Unreadable => {
                if !text_blank || boxes.is_empty() {
                    let mut p = make_text_para(self, runs);
                    take_start(self, &mut p);
                    if matches!(img, Img::Unreadable) && text_blank {
                        p.stand_in = true;
                    }
                    created.push(p);
                }
            }
        }
        if let Img::Some(im) = img {
            let mut p = Para::default();
            p.image = Some(im);
            // The picture takes the alignment of the paragraph it stands in.
            p.align = make_text_para(self, Vec::new()).align;
            created.push(p);
        }
        for tb in boxes {
            let mut p = Para::default();
            p.text_box = Some(tb);
            created.push(p);
        }
        let first = self.paras.len();
        // Bookmarks belong to the paragraph itself, not to a stand-in the caller may drop.
        let first_real = created.iter().position(|p| !p.stand_in).map(|k| first + k).or(if created.is_empty() { None } else { Some(first) });
        for (k, p) in created.into_iter().enumerate() {
            self.paras.push(p);
            if let Some(m) = &master {
                self.para_master.insert(first + k, m.clone());
            }
        }
        let mut names = std::mem::take(&mut self.orphan_bookmarks);
        names.extend(marks_here);
        self.attach_bookmarks(&names, first_real);
        for pc in here {
            let quote = pc.name.as_deref().map(|name| quote_of(c, name)).unwrap_or_default();
            let para = if self.paras.is_empty() { None } else { Some(self.paras.len() - 1) };
            self.comment_names.push((pc.name.clone(), pc.parent.clone()));
            self.comments.push(Comment { author: pc.author, date: pc.date, text: pc.text, para, quote, done: pc.done, ..Default::default() });
        }
    }

    fn table(&mut self, c: &Node) {
        let saved_orphans = std::mem::take(&mut self.orphan_bookmarks); // a bookmark before the table is the table's, not a cell's
        // Each cell's paragraphs are read like body paragraphs (keeping their look), then taken back out of the body.
        let mut rich: Vec<((u32, u32), Vec<Para>)> = Vec::new();
        let mut spans: Vec<((u32, u32), (u32, u32))> = Vec::new();
        let mut shading: Vec<((u32, u32), i32)> = Vec::new();
        let mut text_dir: Vec<((u32, u32), i32)> = Vec::new();
        let mut v_align: Vec<((u32, u32), i32)> = Vec::new();
        let mut cell_pad: Option<f32> = None;
        let mut border_style: Option<i32> = None;
        let mut lines = false;
        // Rows of this table only (a nested table's rows are its cells' business), header rows first as written.
        let mut row_nodes: Vec<&Node> = Vec::new();
        for ch in &c.children {
            match ch.name.as_str() {
                "table:table-row" => row_nodes.push(ch),
                "table:table-header-rows" | "table:table-rows" => row_nodes.extend(ch.kids("table:table-row")),
                _ => {}
            }
        }
        if row_nodes.is_empty() {
            row_nodes = c.all("table:table-row");
        }
        let mut rows: Vec<Vec<String>> = Vec::new();
        for (ri, r) in row_nodes.iter().enumerate() {
            let mut out: Vec<String> = Vec::new();
            for cell in r.children.iter().filter(|n| n.name == "table:table-cell" || n.name == "table:covered-table-cell") {
                let ci = out.len();
                let rep = cell.attr("table:number-columns-repeated").and_then(|v| v.parse::<i32>().ok()).unwrap_or(1).clamp(1, 64) as usize;
                let csn = cell.attr("table:style-name");
                if let Some(csn) = csn {
                    if self.lineage(csn).iter().any(|n| self.cell_lines.get(n) == Some(&true)) {
                        lines = true;
                    }
                }
                if cell.name == "table:covered-table-cell" {
                    out.extend(std::iter::repeat(String::new()).take(rep));
                    continue;
                }
                let rs = cell.attr("table:number-rows-spanned").and_then(|v| v.parse::<i32>().ok()).unwrap_or(1).max(1) as u32;
                let csp = cell.attr("table:number-columns-spanned").and_then(|v| v.parse::<i32>().ok()).unwrap_or(1).max(1) as u32;
                if rs > 1 || csp > 1 {
                    spans.push(((ri as u32, ci as u32), (rs, csp)));
                }
                let shade = hex_color(self.cell_attr(csn, "fo:background-color").as_deref());
                if shade != 0 {
                    shading.push(((ri as u32, ci as u32), shade));
                }
                match self.cell_attr(csn, "style:text-direction").as_deref() {
                    Some("bt-lr" | "lr-bt") => text_dir.push(((ri as u32, ci as u32), 1)),
                    Some("tb-rl" | "tb-lr") => text_dir.push(((ri as u32, ci as u32), 2)),
                    _ => {}
                }
                match self.cell_attr(csn, "style:vertical-align").as_deref() {
                    Some("middle") => v_align.push(((ri as u32, ci as u32), 1)),
                    Some("bottom") => v_align.push(((ri as u32, ci as u32), 2)),
                    _ => {}
                }
                if cell_pad.is_none() {
                    cell_pad = pt(self.cell_attr(csn, "fo:padding-left").or_else(|| self.cell_attr(csn, "fo:padding")).as_deref());
                }
                if border_style.is_none() {
                    let border = ["fo:border", "fo:border-top", "fo:border-bottom", "fo:border-left", "fo:border-right"]
                        .iter()
                        .find_map(|k| self.cell_attr(csn, k).filter(|v| v != "none"));
                    if let Some(border) = border {
                        border_style = Some(if border.contains("double") {
                            1
                        } else if border.contains("dashed") {
                            2
                        } else if border.contains("dotted") {
                            3
                        } else if pt(Some(border.split(' ').next().unwrap_or(""))).unwrap_or(0.0) >= 1.5 {
                            4
                        } else {
                            0
                        });
                    }
                }
                let (n0, c0, b0) = (self.paras.len(), self.comments.len(), self.bookmarks.len());
                self.block(cell, None, false);
                let ps: Vec<Para> = self.paras[n0..].iter().filter(|p| p.text_box.is_none()).cloned().collect();
                self.paras.truncate(n0);
                self.comments.truncate(c0);
                self.bookmarks.truncate(b0); // cell bookmarks have no body paragraph
                self.para_master.retain(|&idx, _| idx < n0);
                self.orphan_bookmarks.clear();
                if ps.iter().any(|p| p.image.is_none() && !p.text().is_empty()) {
                    rich.push(((ri as u32, ci as u32), ps.clone()));
                }
                let text = if ps.is_empty() {
                    cell.all("text:p").iter().map(|p| ptext(p)).collect::<Vec<_>>().join("\n")
                } else {
                    super::rich_text(&ps)
                };
                out.push(text);
                out.extend(std::iter::repeat(String::new()).take(rep - 1));
            }
            rows.push(out);
        }
        let cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        let mut widths: Vec<Option<f32>> = Vec::new();
        for col in c.kids("table:table-column") {
            let w = col.attr("table:style-name").and_then(|sn| self.col_width.get(sn).copied());
            let rep = col.attr("table:number-columns-repeated").and_then(|v| v.parse::<i32>().ok()).unwrap_or(1).clamp(1, 64) as usize;
            widths.extend(std::iter::repeat(w).take(rep));
        }
        if !rows.is_empty() && cols > 0 {
            let padded: Vec<Vec<String>> = rows.into_iter().map(|mut r| {
                r.resize(cols, String::new());
                r
            }).collect();
            let widths = if widths.len() == cols { widths.into_iter().collect::<Option<Vec<_>>>() } else { None };
            let mut td = Table::new(padded, lines, widths);
            td.rich = rich;
            td.spans = spans;
            td.fit_spans();
            td.shading = shading;
            td.text_dir = text_dir;
            td.v_align = v_align;
            if let Some(pad) = cell_pad {
                td.cell_pad = pad.clamp(0.0, 72.0);
            }
            td.border_style = border_style.unwrap_or(0);
            td.repeat_header = c.child("table:table-header-rows").is_some();
            let mut tp = Para::default();
            tp.table = Some(td);
            let idx = self.paras.len();
            self.paras.push(tp);
            if let Some(m) = c.attr("table:style-name").and_then(|sn| self.style_master.get(sn).cloned()) {
                self.para_master.insert(idx, m);
            }
            self.attach_bookmarks(&saved_orphans, Some(idx));
        }
    }
}

/// The message for a file that has a password.
pub const ENCRYPTED: &str = "This file is protected with a password. Voffice cannot open files with a password yet";

/// Reads an .odt (or flat .fodt); tracked changes are accepted, or rejected with `reject` (the document as it
/// was before them).
pub fn read(data: &[u8], reject: bool) -> Result<Doc, DocError> {
    let z = package(data)?;
    let Some(content) = z.get("content.xml") else {
        let zip = data.starts_with(b"PK");
        // An encrypted package (a password) lists its encryption in the manifest.
        let manifest = z.get("META-INF/manifest.xml").map(|m| String::from_utf8_lossy(m).contains("encryption-data")).unwrap_or(false);
        return Err(DocError(if manifest { ENCRYPTED.into() } else if zip { "This file is damaged: its main part is missing".into() } else { "Not an OpenDocument file".into() }));
    };
    if z.get("META-INF/manifest.xml").is_some_and(|m| {
        let m = String::from_utf8_lossy(m);
        m.split("<manifest:file-entry").any(|e| e.contains("\"content.xml\"") && e.contains("encryption-data"))
    }) {
        return Err(DocError(ENCRYPTED.into()));
    }
    // The main part is read even when it is damaged: the text up to the fault is shown, and the document is marked damaged.
    let (mut root, bad_xml) = crate::xml::parse_marked(content).map_err(|_| DocError("This file is damaged: its main part cannot be read".into()))?;
    let damaged = bad_xml || z.contains_key(&format!("{DAMAGED_MARK}content.xml"));
    let styles_root = z.get("styles.xml").and_then(|b| crate::xml::parse(b).ok());
    let region_nodes = root.all("text:changed-region");
    let tracked_changes = region_nodes.len() as i32;
    let mut regions: Vec<(String, bool, String)> = Vec::new();
    for r in &region_nodes {
        let Some(id) = r.attr("text:id").or_else(|| r.attr("xml:id")) else { continue };
        if r.child("text:insertion").is_some() {
            regions.push((id.to_string(), false, String::new()));
        } else if let Some(del) = r.child("text:deletion") {
            let text = del.kids("text:p").map(ptext).collect::<Vec<_>>().join(" ");
            regions.push((id.to_string(), true, text));
        }
    }
    if reject && tracked_changes > 0 {
        reject_regions(&mut root, &regions);
    }
    let mut reader = Reader {
        z: &z,
        fmt: HashMap::new(),
        align_of: HashMap::new(),
        col_width: HashMap::new(),
        cell_lines: HashMap::new(),
        graphic_props: HashMap::new(),
        cell_props: HashMap::new(),
        para_props: HashMap::new(),
        style_display: HashMap::new(),
        style_master: HashMap::new(),
        parent_of: HashMap::new(),
        numbered_lists: HashSet::new(),
        looks: OdtLooks::new(styles_root.as_ref(), &root),
        paras: Vec::new(),
        notes: Vec::new(),
        comments: Vec::new(),
        bookmarks: Vec::new(),
        pending: Vec::new(),
        pending_bookmarks: Vec::new(),
        orphan_bookmarks: Vec::new(),
        para_master: HashMap::new(),
        page_now: None,
        concealed: false,
        section_ends: Vec::new(),
        list_depth: 0,
        item_start: None,
        endnotes: Vec::new(),
        comment_names: Vec::new(),
    };
    // Content styles first, then styles.xml: the latter win where both define a name (as in Kotlin).
    let mut style_nodes: Vec<&Node> = root.all("style:style");
    if let Some(s) = &styles_root {
        style_nodes.extend(s.all("style:style"));
    }
    for st in style_nodes {
        let Some(name) = st.attr("style:name") else { continue };
        let name = name.to_string();
        if let Some(d) = st.attr("style:display-name") {
            reader.style_display.insert(name.clone(), d.to_string());
        }
        if let Some(m) = st.attr("style:master-page-name") {
            reader.style_master.insert(name.clone(), m.to_string());
        }
        if let Some(tp) = st.child("style:text-properties") {
            let w = tp.attr("fo:font-weight");
            let under = tp.attr("style:text-underline-style").unwrap_or("none");
            reader.fmt.insert(
                name.clone(),
                F {
                    b: w == Some("bold") || w.and_then(|v| v.parse::<i32>().ok()).unwrap_or(0) >= 600,
                    i: tp.attr("fo:font-style") == Some("italic"),
                    u: under != "none",
                    size: tp.attr("fo:font-size").filter(|v| !v.ends_with('%')).and_then(|v| pt(Some(v))).unwrap_or(0.0),
                    color: hex_color(tp.attr("fo:color")),
                    font: tp.attr("style:font-name").map(|v| v.to_string()),
                    s: tp.attr("style:text-line-through-style").unwrap_or("none") != "none" && tp.attr("style:text-line-through-type") != Some("double"),
                    hl: hex_color(tp.attr("fo:background-color")),
                    va: position(tp.attr("style:text-position")),
                    link: None,
                    u_style: if tp.attr("style:text-underline-type") == Some("double") {
                        1
                    } else if under == "dotted" {
                        2
                    } else if under == "wave" {
                        3
                    } else if matches!(under, "dashed" | "long-dash" | "dot-dash" | "dot-dot-dash") {
                        4
                    } else {
                        0
                    },
                    spacing: tp.attr("fo:letter-spacing").filter(|v| *v != "normal").and_then(|v| pt(Some(v))).unwrap_or(0.0),
                    small_caps: tp.attr("fo:font-variant") == Some("small-caps") || tp.attr("style:font-variant") == Some("small-caps"),
                    ds: tp.attr("style:text-line-through-style").unwrap_or("none") != "none" && tp.attr("style:text-line-through-type") == Some("double"),
                    caps: tp.attr("fo:text-transform") == Some("uppercase"),
                    hidden: tp.attr("text:display").map(|v| v == "none"),
                },
            );
        }
        if let Some(cp) = st.child("style:table-column-properties") {
            let w = cp
                .attr("style:rel-column-width")
                .and_then(|v| v.strip_suffix('*').unwrap_or(v).parse::<f32>().ok())
                .or_else(|| pt(cp.attr("style:column-width")));
            if let Some(w) = w {
                reader.col_width.insert(name.clone(), w);
            }
        }
        if let Some(cp) = st.child("style:table-cell-properties") {
            reader.cell_props.insert(name.clone(), cp.clone());
            // A cell draws a line if fo:border or any of its sides is a visible border.
            let lines = ["fo:border", "fo:border-top", "fo:border-bottom", "fo:border-left", "fo:border-right"]
                .iter()
                .any(|k| cp.attr(k).map_or(false, |v| v != "none" && !v.starts_with("0pt") && !v.starts_with("0in") && !v.starts_with("0cm")));
            reader.cell_lines.insert(name.clone(), lines);
        }
        if let Some(gp) = st.child("style:graphic-properties") {
            reader.graphic_props.insert(name.clone(), gp.clone());
        }
        if let Some(pp) = st.child("style:paragraph-properties") {
            reader.para_props.insert(name.clone(), pp.clone());
            if let Some(a) = pp.attr("fo:text-align") {
                reader.align_of.insert(
                    name.clone(),
                    match a {
                        "center" => 1,
                        "end" | "right" => 2,
                        "justify" => 3,
                        _ => 0,
                    },
                );
            }
        }
    }
    // Parents and list kinds: content first, first definition wins for parents (as in Kotlin).
    let style_roots: Vec<&Node> = [Some(&root), styles_root.as_ref()].into_iter().flatten().collect();
    for r in &style_roots {
        for st in r.all("style:style") {
            if let (Some(n), Some(p)) = (st.attr("style:name"), st.attr("style:parent-style-name")) {
                reader.parent_of.entry(n.to_string()).or_insert_with(|| p.to_string());
            }
        }
        for ls in r.all("text:list-style") {
            if ls.children.first().map(|c| c.name.as_str()) == Some("text:list-level-style-number") {
                if let Some(n) = ls.attr("style:name") {
                    reader.numbered_lists.insert(n.to_string());
                }
            }
        }
    }
    if let Some(body) = root.all("office:text").first() {
        reader.block(body, None, true);
    }
    let orphans = std::mem::take(&mut reader.orphan_bookmarks);
    let last = if reader.paras.is_empty() { None } else { Some(reader.paras.len() - 1) };
    reader.attach_bookmarks(&orphans, last);
    // Master pages by name (the first is the document's; "VofficeSection…" ones carry later sections' header/footer).
    let masters: Vec<&Node> = styles_root.as_ref().map(|s| s.all("style:master-page")).unwrap_or_default();
    let hf_of = |mp: Option<&Node>, tag: &str| -> String {
        let text = mp
            .and_then(|m| m.child(tag))
            .map(|h| h.all("text:p").iter().map(|p| field_text(p)).collect::<Vec<_>>().join("\n"))
            .unwrap_or_default();
        kt::trim(&text).to_string()
    };
    // A top-level text:section that does not run to the end of the document ends a section after its last paragraph.
    let mut breaks: Vec<usize> = Vec::new();
    for b in &reader.section_ends {
        if *b >= 1 && *b < reader.paras.len() && !breaks.contains(b) {
            breaks.push(*b);
        }
    }
    // Another master page with another paper or other margins starts a section too. (Other apps write no text:section for it.)
    let mut now = reader.para_master.get(&0).and_then(|m| reader.looks.masters.get(m)).unwrap_or(&reader.looks.page).clone();
    let mut own: HashMap<usize, String> = HashMap::new();
    let mut ends: Vec<(usize, PageSetup)> = Vec::new();
    for i in 1..reader.paras.len() {
        let next = reader.para_master.get(&i).and_then(|m| reader.looks.masters.get(m));
        let other = next.is_some_and(|n| *n != now);
        if other && !breaks.contains(&i) {
            breaks.push(i);
            own.insert(i, reader.para_master[&i].clone());
        }
        if breaks.contains(&i) {
            ends.push((i - 1, now.clone()));
        }
        if let Some(n) = next {
            now = n.clone();
        }
    }
    breaks.sort_unstable();
    let last_page = now;
    for (i, page) in ends {
        reader.paras[i].section_break = true;
        reader.paras[i].section_page = (page != last_page).then(|| std::sync::Arc::new(page));
    }
    let section_props: Vec<SectionProps> = breaks
        .iter()
        .map(|b| {
            let mp = reader
                .para_master
                .get(b)
                .filter(|name| name.starts_with("VofficeSection") || own.contains_key(b))
                .and_then(|name| masters.iter().find(|m| m.attr("style:name") == Some(name.as_str())).copied());
            SectionProps { header: hf_of(mp, "style:header"), footer: hf_of(mp, "style:footer") }
        })
        .collect();
    // Custom styles come back under their model id; line numbering comes from its configuration element.
    let base_looks = reader.looks.looks();
    let mut by_id: Vec<(String, Look)> = Vec::new();
    for (k, v) in base_looks.by_id {
        let key = if let Some(rest) = k.strip_prefix("VofficeCustom_") {
            let name = reader.style_display.get(&k).cloned().unwrap_or_else(|| rest.replace("_20_", " "));
            format!("{CUSTOM_PREFIX}{name}")
        } else {
            k
        };
        match by_id.iter_mut().find(|(existing, _)| *existing == key) {
            Some(slot) => slot.1 = v,
            None => by_id.push((key, v)),
        }
    }
    // LibreOffice writes this element into every document and turns it off with text:number-lines="false".
    let lines = style_roots.iter().find_map(|r| r.all("text:linenumbering-configuration").into_iter().next()).filter(|n| n.attr("text:number-lines") != Some("false"));
    let mut page = last_page;
    if let Some(n) = lines {
        let step = n.attr("text:increment").and_then(|v| v.parse::<i32>().ok()).unwrap_or(1).clamp(1, 100);
        let by_page = n.attr("text:restart-on-page") == Some("true");
        let set = |p: &mut PageSetup| (p.line_numbers, p.line_step, p.line_restart) = (true, step, by_page);
        set(&mut page);
        for p in reader.paras.iter_mut().filter_map(|p| p.section_page.as_mut()) {
            set(std::sync::Arc::make_mut(p));
        }
    }
    let looks = Looks { by_style: base_looks.by_style, by_id, page, bullets: Vec::new() };
    let mut paras = reader.paras;
    lists::drop_needless_starts(&mut paras);
    let mut doc = Doc::new(paras, looks);
    doc.footnotes = reader.notes;
    doc.endnotes = reader.endnotes;
    doc.comments = reader.comments;
    // Replies name the annotation they answer.
    let names = &reader.comment_names;
    for k in 0..doc.comments.len().min(names.len()) {
        if let Some(parent) = &names[k].1 {
            doc.comments[k].parent = names.iter().position(|(n, _)| n.as_deref() == Some(parent.as_str()));
        }
    }
    threads::fit(&mut doc.comments);
    doc.bookmarks = reader.bookmarks;
    doc.sections = section_props;
    // syncSections, before the header/footer are set (as in Kotlin, so padded sections stay blank).
    let n_breaks = doc.paras.iter().filter(|p| p.section_break).count();
    while doc.sections.len() < n_breaks {
        doc.sections.push(SectionProps { header: doc.header.clone(), footer: doc.footer.clone() });
    }
    doc.sections.truncate(n_breaks);
    doc.tracked_changes = tracked_changes;
    // Header and footer of the first master page, with page-number / page-count fields as {PAGE} / {PAGES}.
    let master = masters.first().copied();
    doc.header = hf_of(master, "style:header");
    doc.footer = hf_of(master, "style:footer");
    // ODF 1.3 first-page header / footer (Writer's "Same content on first page" turned off).
    if master.map_or(false, |m| m.child("style:header-first").is_some() || m.child("style:footer-first").is_some()) {
        doc.first_page = true;
        doc.first_header = hf_of(master, "style:header-first");
        doc.first_footer = hf_of(master, "style:footer-first");
    }
    // Writer's left pages are the even ones (Word's "Different odd and even pages").
    let left = |tag: &str| master.and_then(|m| m.child(tag)).filter(|h| h.attr("style:display") != Some("false"));
    if left("style:header-left").is_some() || left("style:footer-left").is_some() {
        doc.even_odd = true;
        doc.even_header = hf_of(master, "style:header-left");
        doc.even_footer = hf_of(master, "style:footer-left");
    }
    doc.damaged = damaged;
    doc.fonts = crate::font_file::in_package(&|n| z.get(n).cloned());
    Ok(doc)
}

// ------------------------------------------------------------------ writing

fn c_hex(v: i32) -> String {
    format!("#{:06x}", v & 0xFFFFFF)
}

fn n_pt(v: f32) -> String {
    format!("{}pt", kt::fixed(v as f64, 2))
}

/// The writer's automatic-style registries: one style per distinct paragraph appearance, run format, graphic
/// and table-cell appearance, numbered in first-use order as in Kotlin.
#[derive(Default)]
struct Writer {
    /// The page of the section that is being written.
    page: PageSetup,
    fonts: Vec<String>,
    p_styles: Vec<((String, String, String), String)>, // (parent, master, props) -> name
    t_styles: Vec<(String, String)>,
    g_styles: Vec<(String, String)>,
    c_styles: Vec<(String, String)>,
    // Where each key is in the lists above: a long table has a style lookup for each cell.
    p_index: HashMap<(String, String, String), usize>,
    t_index: HashMap<String, usize>,
    g_index: HashMap<String, usize>,
    c_index: HashMap<String, usize>,
    pictures: Vec<(String, Vec<u8>)>,
    tables: Vec<(usize, Vec<f32>)>, // column count and fractions, for the automatic table styles
    table_masters: Vec<String>,
    /// The width of the text at each table.
    table_pages: Vec<f32>,
    custom_name: Vec<(String, String)>, // model style id -> ODF style name
    section_start: HashMap<usize, usize>,
    body: String,
    open: Option<PStyle>,
    depth: i32,
    item_open: [bool; (lists::MAX + 1) as usize],
    /// Which of keep with next, keep together and widow control some style of the document turns on: a style that has
    /// one of those off then writes it off, so it does not take it from its parent.
    keeps_used: [bool; 3],
}

impl Writer {
    fn text_props(&mut self, font: Option<&str>, size: f32, color: i32, b: Option<bool>, i: Option<bool>, u: bool, strike: bool, hl: i32, va: i32, u_style: i32, spacing: f32, small_caps: bool) -> String {
        let mut sb = String::from("<style:text-properties");
        if let Some(f) = font {
            if !self.fonts.iter().any(|x| x == f) {
                self.fonts.push(f.to_string());
            }
            sb.push_str(&format!(" style:font-name=\"{}\"", esc(f)));
        }
        if size > 0.0 {
            sb.push_str(&format!(" fo:font-size=\"{}\"", n_pt(size)));
        }
        if color != 0 {
            sb.push_str(&format!(" fo:color=\"{}\"", c_hex(color)));
        }
        if let Some(b) = b {
            sb.push_str(if b { " fo:font-weight=\"bold\"" } else { " fo:font-weight=\"normal\"" });
        }
        if let Some(i) = i {
            sb.push_str(if i { " fo:font-style=\"italic\"" } else { " fo:font-style=\"normal\"" });
        }
        if u {
            let style = match u_style {
                2 => "dotted",
                3 => "wave",
                4 => "dashed",
                _ => "solid",
            };
            let kind = if u_style == 1 { "double" } else { "single" };
            sb.push_str(&format!(
                " style:text-underline-style=\"{style}\" style:text-underline-type=\"{kind}\" style:text-underline-width=\"auto\" style:text-underline-color=\"font-color\""
            ));
        }
        if strike {
            sb.push_str(" style:text-line-through-style=\"solid\"");
        }
        if hl != 0 {
            sb.push_str(&format!(" fo:background-color=\"{}\"", c_hex(hl)));
        }
        if va != 0 {
            sb.push_str(if va == 1 { " style:text-position=\"super 58%\"" } else { " style:text-position=\"sub 58%\"" });
        }
        if spacing != 0.0 {
            sb.push_str(&format!(" fo:letter-spacing=\"{}\"", n_pt(spacing)));
        }
        if small_caps {
            sb.push_str(" fo:font-variant=\"small-caps\"");
        }
        sb.push_str("/>");
        sb
    }

    fn para_props(&self, l: &Look, align: i32, before: f32, after: f32, line: f32, indent: f32, first: f32, break_before: bool, drop_cap: bool) -> String {
        let mut sb = format!(
            "<style:paragraph-properties fo:margin-top=\"{}\" fo:margin-bottom=\"{}\" fo:line-height=\"{}%\"",
            n_pt(before),
            n_pt(after),
            kt::round(line * 100.0)
        );
        sb.push_str(&format!(
            " fo:text-align=\"{}\" style:contextual-spacing=\"{}\"",
            ["start", "center", "end", "justify"][align.clamp(0, 3) as usize],
            l.contextual
        ));
        if indent != 0.0 {
            sb.push_str(&format!(" fo:margin-left=\"{}\"", n_pt(indent)));
        }
        if first != 0.0 {
            sb.push_str(&format!(" fo:text-indent=\"{}\"", n_pt(first)));
        }
        if l.rule_below != 0 {
            sb.push_str(&format!(" fo:border-bottom=\"0.75pt solid {}\" fo:padding-bottom=\"4pt\"", c_hex(l.rule_below)));
        }
        if break_before {
            sb.push_str(" fo:break-before=\"page\"");
        }
        if drop_cap {
            sb.push_str("><style:drop-cap style:length=\"1\" style:lines=\"3\" style:distance=\"0.08in\"/></style:paragraph-properties>");
        } else {
            sb.push_str("/>");
        }
        sb
    }

    fn g_name(&mut self, props: String) -> String {
        intern(&mut self.g_styles, &mut self.g_index, props, 'G')
    }

    fn p_name(&mut self, doc: &Doc, p: &Para, para_index: Option<usize>) -> String {
        let l = doc.looks.of(p);
        let props = with_numbers(with_keeps(self.para_props(&l, p.align, p.before.unwrap_or(l.before), p.after.unwrap_or(l.after), p.line.unwrap_or(l.line), p.indent, p.first_line, p.page_break, p.drop_cap), para_keeps(p, &l, self.keeps_used)), p.no_line_numbers || l.no_line_numbers)
            + &self.text_props(Some(&l.font.clone()), l.size_pt, l.color, Some(l.bold), Some(l.italic), false, false, 0, 0, 0, 0.0, false).replace("/>", if p.is_hidden() { " text:display=\"none\"/>" } else { "/>" });
        let parent = p
            .style_id
            .as_ref()
            .and_then(|id| self.custom_name.iter().find(|(k, _)| k == id).map(|(_, v)| v.clone()))
            .unwrap_or_else(|| {
                if p.style_id.as_deref() == Some(CAPTION_ID) {
                    CAPTION_ID.to_string()
                } else {
                    std_name(p.style).to_string()
                }
            });
        let master = para_index.and_then(|i| self.section_start.get(&i)).map(|s| format!("VofficeSection{}", s + 1)).unwrap_or_default();
        let key = (parent, master, props);
        intern(&mut self.p_styles, &mut self.p_index, key, 'P')
    }

    fn t_name(&mut self, r: &Run) -> Option<String> {
        if !(r.b || r.i || r.u || r.strike || r.size > 0.0 || r.color != 0 || r.font.is_some() || r.hl != 0 || r.va != 0 || r.spacing != 0.0 || r.small_caps || r.double_strike || r.caps || r.hidden) {
            return None;
        }
        let props = self.text_props(
            r.font.as_deref(),
            r.size,
            r.color,
            if r.b { Some(true) } else { None },
            if r.i { Some(true) } else { None },
            r.u,
            r.strike && !r.double_strike,
            r.hl,
            r.va,
            r.u_style,
            r.spacing,
            r.small_caps,
        );
        // Double strikethrough and capitals, after the other properties.
        let mut more = String::new();
        if r.double_strike {
            more.push_str(" style:text-line-through-style=\"solid\" style:text-line-through-type=\"double\"");
        }
        if r.caps {
            more.push_str(" fo:text-transform=\"uppercase\"");
        }
        if r.hidden {
            more.push_str(" text:display=\"none\"");
        }
        let props = if more.is_empty() { props } else { format!("{}{more}/>", props.strip_suffix("/>").unwrap_or(&props)) };
        Some(intern(&mut self.t_styles, &mut self.t_index, props, 'T'))
    }

    fn bookmarks_xml(&self, doc: &Doc, para_index: usize) -> String {
        doc.bookmarks
            .iter()
            .filter(|b| b.para == Some(para_index))
            .map(|b| format!("<text:bookmark text:name=\"{}\"/>", esc(&b.name)))
            .collect()
    }

    fn runs_xml(&mut self, doc: &Doc, p: &Para) -> String {
        let mut sb = String::new();
        for r in &p.runs {
            for (piece, note) in endnotes::split_all(&r.text, doc.footnotes.len(), doc.endnotes.len()) {
                if let NoteRef::End(e) = note {
                    // an endnote mark: the endnote itself, numbered i, ii, iii as Writer numbers endnotes
                    sb.push_str(&format!("<text:note text:id=\"edn{e}\" text:note-class=\"endnote\"><text:note-citation>{}</text:note-citation><text:note-body>", lists::roman(e as i32)));
                    for line in doc.endnotes[e - 1].split('\n') {
                        sb.push_str(&format!("<text:p text:style-name=\"Endnote\">{}</text:p>", esc(line)));
                    }
                    sb.push_str("</text:note-body></text:note>");
                    continue;
                }
                let note = if let NoteRef::Foot(n) = note { n } else { 0 };
                if note > 0 {
                    // a footnote mark: the note itself, with its text
                    sb.push_str(&format!("<text:note text:id=\"ftn{note}\" text:note-class=\"footnote\"><text:note-citation>{note}</text:note-citation><text:note-body>"));
                    for line in doc.footnotes[note - 1].split('\n') {
                        sb.push_str(&format!("<text:p text:style-name=\"Footnote\">{}</text:p>", esc(line)));
                    }
                    sb.push_str("</text:note-body></text:note>");
                    continue;
                }
                if piece.is_empty() {
                    continue;
                }
                let t = esc(&piece).replace('\t', "<text:tab/>").replace('\n', "<text:line-break/>");
                let t = collapse_spaces(&t);
                let inner = match self.t_name(r) {
                    Some(tn) => format!("<text:span text:style-name=\"{tn}\">{t}</text:span>"),
                    None => t,
                };
                match &r.link {
                    Some(link) => sb.push_str(&format!("<text:a xlink:type=\"simple\" xlink:href=\"{}\">{inner}</text:a>", esc(link))),
                    None => sb.push_str(&inner),
                }
            }
        }
        sb
    }

    fn close_to(&mut self, target: i32) {
        while self.depth > target {
            if self.item_open[self.depth as usize] {
                self.body.push_str("</text:list-item>");
                self.item_open[self.depth as usize] = false;
            }
            self.body.push_str("</text:list>");
            self.depth -= 1;
        }
    }

    fn close_list(&mut self) {
        self.close_to(-1);
        self.open = None;
    }

    fn cell_name(&mut self, t: &Table, shade: Option<i32>, dir: Option<i32>, va: Option<i32>) -> String {
        let border = if !t.borders {
            "none"
        } else {
            match t.border_style {
                1 => "1pt double #000000",
                2 => "0.5pt dashed #000000",
                3 => "0.5pt dotted #000000",
                4 => "2pt solid #000000",
                _ => "0.5pt solid #000000",
            }
        };
        let mut sb = format!(
            "<style:table-cell-properties fo:padding-left=\"{}\" fo:padding-right=\"{}\" fo:padding-top=\"{}\" fo:padding-bottom=\"{}\" fo:border=\"{border}\"",
            n_pt(t.cell_pad),
            n_pt(t.cell_pad),
            n_pt(t.cell_pad / 2.0),
            n_pt(t.cell_pad / 2.0)
        );
        if let Some(shade) = shade {
            sb.push_str(&format!(" fo:background-color=\"{}\"", c_hex(shade)));
        }
        match dir {
            Some(1) => sb.push_str(" style:text-direction=\"bt-lr\""),
            Some(2) => sb.push_str(" style:text-direction=\"tb-rl\""),
            _ => {}
        }
        match va {
            Some(1) => sb.push_str(" style:vertical-align=\"middle\""),
            Some(2) => sb.push_str(" style:vertical-align=\"bottom\""),
            _ => {}
        }
        sb.push_str("/>");
        intern(&mut self.c_styles, &mut self.c_index, sb, 'C')
    }
}

/// The pagination an automatic paragraph style writes: what is on, and what is off where a parent style could turn it on
/// (`used`) or the paragraph turns it off itself.
fn para_keeps(p: &Para, l: &Look, used: [bool; 3]) -> [Option<bool>; 3] {
    let (next, lines, widow) = p.keeps(l);
    let say = |on: bool, own: Option<bool>, used: bool| if on { Some(true) } else if used || own == Some(false) { Some(false) } else { None };
    [say(next, p.keep_next, used[0]), say(lines, p.keep_lines, used[1]), say(widow, p.widow, used[2])]
}

/// Paragraph properties of lines that have no line numbers.
fn with_numbers(props: String, off: bool) -> String {
    match props.strip_prefix("<style:paragraph-properties").filter(|_| off) {
        Some(rest) => format!("<style:paragraph-properties text:number-lines=\"false\"{rest}"),
        None => props,
    }
}

/// Paragraph properties with keep with next, keep together and widows / orphans added (None: not written).
fn with_keeps(props: String, k: [Option<bool>; 3]) -> String {
    let mut more = String::new();
    match k[0] {
        Some(true) => more.push_str(" fo:keep-with-next=\"always\""),
        Some(false) => more.push_str(" fo:keep-with-next=\"auto\""),
        None => {}
    }
    match k[1] {
        Some(true) => more.push_str(" fo:keep-together=\"always\""),
        Some(false) => more.push_str(" fo:keep-together=\"auto\""),
        None => {}
    }
    match k[2] {
        Some(true) => more.push_str(" fo:widows=\"2\" fo:orphans=\"2\""),
        Some(false) => more.push_str(" fo:widows=\"0\" fo:orphans=\"0\""),
        None => {}
    }
    if more.is_empty() {
        return props;
    }
    const TAG: &str = "<style:paragraph-properties";
    match props.strip_prefix(TAG) {
        Some(rest) => format!("{TAG}{more}{rest}"),
        None => props,
    }
}

/// The pagination a named style writes: what it turns on, and what it has off where another style turns it on (`used`).
fn look_keeps(l: &Look, used: [bool; 3]) -> [Option<bool>; 3] {
    let say = |on: bool, used: bool| if on { Some(true) } else if used { Some(false) } else { None };
    [say(l.keep_next, used[0]), say(l.keep_lines, used[1]), say(l.widow, used[2])]
}

fn std_name(s: PStyle) -> &'static str {
    match s {
        PStyle::Body => "Standard",
        PStyle::Title => "Title",
        PStyle::H1 => "Heading_20_1",
        PStyle::H2 => "Heading_20_2",
        PStyle::H3 => "Heading_20_3",
        PStyle::Subtitle => "Subtitle",
        PStyle::H4 => "Heading_20_4",
        PStyle::H5 => "Heading_20_5",
        PStyle::H6 => "Heading_20_6",
        PStyle::Code => "Preformatted_20_Text",
        PStyle::Quote => "Quotations",
        PStyle::Bullet | PStyle::Number => "List_20_Paragraph",
    }
}

fn display_name(name: &str) -> &str {
    match name {
        "Standard" => "Standard",
        "Title" => "Title",
        "Heading_20_1" => "Heading 1",
        "Heading_20_2" => "Heading 2",
        "Heading_20_3" => "Heading 3",
        "Subtitle" => "Subtitle",
        "Heading_20_4" => "Heading 4",
        "Heading_20_5" => "Heading 5",
        "Heading_20_6" => "Heading 6",
        "Preformatted_20_Text" => "Preformatted Text",
        "Quotations" => "Quotations",
        "List_20_Paragraph" => "List Paragraph",
        other => other,
    }
}

/// Runs of two or more spaces become one space and a text:s for the rest (Kotlin's ` {2,}` replace).
fn collapse_spaces(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut spaces = 0usize;
    for ch in t.chars() {
        if ch == ' ' {
            spaces += 1;
            continue;
        }
        if spaces >= 2 {
            out.push_str(&format!(" <text:s text:c=\"{}\"/>", spaces - 1));
        } else if spaces == 1 {
            out.push(' ');
        }
        spaces = 0;
        out.push(ch);
    }
    if spaces >= 2 {
        out.push_str(&format!(" <text:s text:c=\"{}\"/>", spaces - 1));
    } else if spaces == 1 {
        out.push(' ');
    }
    out
}

/// LibreOffice's namespace for its additions to ODF (comment replies and resolved comments).
const LOEXT: &str = "urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0";

fn hf_xml(tag: &str, text: &str, force: bool) -> String {
    if kt::blank(text) && !force {
        return String::new();
    }
    let mut sb = format!("<style:{tag}>");
    for line in text.split('\n') {
        sb.push_str("<text:p text:style-name=\"HeaderFooter\">");
        sb.push_str(
            &esc(line)
                .replace(notes::PAGE, "<text:page-number text:select-page=\"current\">1</text:page-number>")
                .replace(notes::PAGES, "<text:page-count>1</text:page-count>"),
        );
        sb.push_str("</text:p>");
    }
    sb.push_str(&format!("</style:{tag}>"));
    sb
}

/// A document with its stand-in paragraphs (for pictures written right after them) taken out and comment /
/// bookmark paragraph indexes moved onto the picture paragraph, as the app model holds it.
fn without_stand_ins(doc: &Doc) -> Doc {
    let mut out = doc.clone();
    let keep: Vec<bool> = doc
        .paras
        .iter()
        .enumerate()
        .map(|(i, p)| !(p.stand_in && doc.paras.get(i + 1).map_or(false, |q| q.image.is_some())))
        .collect();
    if keep.iter().all(|k| *k) {
        return out;
    }
    // Old index -> new index; a dropped stand-in points at the picture that follows it.
    let mut map: Vec<Option<usize>> = vec![None; doc.paras.len()];
    let mut next = 0usize;
    for (i, k) in keep.iter().enumerate() {
        if *k {
            map[i] = Some(next);
            next += 1;
        }
    }
    for i in 0..doc.paras.len() {
        if map[i].is_none() {
            map[i] = (i + 1..doc.paras.len()).find_map(|j| map[j]);
        }
    }
    out.paras = doc.paras.iter().zip(&keep).filter(|(_, k)| **k).map(|(p, _)| p.clone()).collect();
    if out.paras.is_empty() {
        out.paras.push(Para::default());
    }
    for b in &mut out.bookmarks {
        b.para = b.para.and_then(|i| map.get(i).copied().flatten());
    }
    for c in &mut out.comments {
        c.para = c.para.and_then(|i| map.get(i).copied().flatten());
    }
    out
}

/// Writes an .odt that looks like the document: named styles with the document's looks and its page in
/// styles.xml, one automatic paragraph style per distinct look / alignment / spacing / page break, text styles
/// for run formatting, tables and pictures. Tracked changes are accepted first (only .docx keeps them).
pub fn write(doc: &Doc) -> Vec<u8> {
    let accepted = doc.accepted();
    let m = without_stand_ins(&accepted);
    let threaded = threads::in_thread(&m.comments);
    let lk = &m.looks;
    let pages = m.section_pages();
    let mut w = Writer { depth: -1, page: pages[0].clone(), ..Writer::default() };
    for l in lk.by_style.iter().map(|(_, l)| l).chain(lk.by_id.iter().map(|(_, l)| l)) {
        w.keeps_used = [w.keeps_used[0] || l.keep_next, w.keeps_used[1] || l.keep_lines, w.keeps_used[2] || l.widow];
    }
    // Custom styles are named styles too: the display name is the user's name, the style name carries a marker
    // so reading the file back knows it is one of ours (a plain named style from another app stays a plain style).
    let mut custom_ids: Vec<String> = Vec::new();
    for id in lk.by_id.iter().map(|(k, _)| k.clone()).chain(m.paras.iter().filter_map(|p| p.style_id.clone())) {
        if id.starts_with(CUSTOM_PREFIX) && !custom_ids.contains(&id) {
            custom_ids.push(id);
        }
    }
    for id in custom_ids {
        let clean: String = id[CUSTOM_PREFIX.len()..]
            .replace(' ', "_20_")
            .chars()
            .map(|ch| if ch.is_ascii_alphanumeric() || ch == '_' { ch } else { '_' })
            .collect();
        let clean = if clean.is_empty() { "Style".to_string() } else { clean };
        let mut name = format!("VofficeCustom_{clean}");
        let mut k = 2;
        while w.custom_name.iter().any(|(_, v)| *v == name) {
            name = format!("VofficeCustom_{clean}_{k}");
            k += 1;
        }
        w.custom_name.push((id, name));
    }
    let mut named = String::new();
    // The named styles in Kotlin's order, one per distinct ODF name (Bullet and Number share List Paragraph).
    let std_order = [
        PStyle::Body,
        PStyle::Title,
        PStyle::H1,
        PStyle::H2,
        PStyle::H3,
        PStyle::Subtitle,
        PStyle::H4,
        PStyle::H5,
        PStyle::H6,
        PStyle::Code,
        PStyle::Quote,
        PStyle::Bullet,
        PStyle::Number,
    ];
    let mut seen_names: Vec<&str> = Vec::new();
    for st in std_order {
        let name = std_name(st);
        if seen_names.contains(&name) {
            continue;
        }
        seen_names.push(name);
        let l = lk.style(st).cloned().unwrap_or_else(|| lk.body());
        if name == "Standard" {
            named.push_str("<style:style style:name=\"Standard\" style:display-name=\"Standard\" style:family=\"paragraph\">");
            named.push_str(&with_numbers(with_keeps(w.para_props(&l, l.align.max(0), l.before, l.after, l.line, 0.0, 0.0, false, false), look_keeps(&l, w.keeps_used)), l.no_line_numbers));
            named.push_str(&w.text_props(Some(&l.font.clone()), l.size_pt, l.color, Some(l.bold), Some(l.italic), false, false, 0, 0, 0, 0.0, false));
            named.push_str("</style:style>");
        } else {
            named_style(&mut w, &mut named, name, display_name(name), &l);
        }
    }
    if lk.id(CAPTION_ID).is_some() || m.paras.iter().any(|p| p.style_id.as_deref() == Some(CAPTION_ID)) {
        let l = lk.id(CAPTION_ID).cloned().unwrap_or_else(|| Look { size_pt: 10.0, italic: true, align: 1, ..lk.body() });
        named_style(&mut w, &mut named, CAPTION_ID, "Caption", &l);
    }
    for (id, name) in w.custom_name.clone() {
        let l = lk
            .id(&id)
            .cloned()
            .or_else(|| m.paras.iter().find(|p| p.style_id.as_deref() == Some(id.as_str())).map(|p| lk.of(p)))
            .unwrap_or_else(|| lk.body());
        named_style(&mut w, &mut named, &name, &id[CUSTOM_PREFIX.len()..], &l);
    }
    // Sections after the first get their header/footer from their own master page (the ODF way); the section
    // index of each paragraph is worked out once, here. Only a section's first paragraph names its master
    // page: naming one on a paragraph starts a new page there.
    let mut sect = 0usize;
    let mut prev_break = false;
    for (i, p) in m.paras.iter().enumerate() {
        if sect > 0 && prev_break {
            w.section_start.insert(i, sect);
        }
        prev_break = p.section_break;
        if p.section_break {
            sect += 1;
        }
    }
    let section_count = sect + 1;
    // With section breaks, each section's paragraphs are wrapped in a text:section of their own.
    let mut sect_no = 1usize;
    if section_count > 1 {
        w.body.push_str("<text:section text:name=\"Section1\" text:style-name=\"Sect1\">");
    }
    for pi in 0..m.paras.len() {
        let p = m.paras[pi].clone();
        if (p.style != PStyle::Bullet && p.style != PStyle::Number) || p.is_block() {
            w.close_list();
        }
        if let Some(t) = &p.table {
            write_table(&mut w, &m, pi, t);
        } else if let Some(im) = &p.image {
            write_image(&mut w, &m, pi, &p, im);
        } else if let Some(tb) = &p.text_box {
            write_text_box(&mut w, &m, pi, &p, tb);
        } else {
            if p.style == PStyle::Bullet || p.style == PStyle::Number {
                if w.open != Some(p.style) {
                    w.close_list();
                    w.body.push_str(if p.style == PStyle::Bullet {
                        "<text:list text:style-name=\"LB\">"
                    } else {
                        "<text:list text:style-name=\"LN\">"
                    });
                    w.open = Some(p.style);
                    w.depth = 0;
                    w.item_open[0] = false;
                }
                let l = p.level.clamp(0, lists::MAX);
                if w.depth > l {
                    w.close_to(l);
                }
                while w.depth < l {
                    if !w.item_open[w.depth as usize] {
                        w.body.push_str("<text:list-item>");
                        w.item_open[w.depth as usize] = true;
                    }
                    w.body.push_str("<text:list>");
                    w.depth += 1;
                    w.item_open[w.depth as usize] = false;
                }
                if w.item_open[w.depth as usize] {
                    w.body.push_str("</text:list-item>");
                    w.item_open[w.depth as usize] = false;
                }
            }
            let level = p.style.outline();
            let tag = if level > 0 { "text:h" } else { "text:p" };
            let mut anns = String::new();
            let mut ann_ends = String::new();
            for (k, c) in m.comments.iter().enumerate().filter(|(_, c)| c.para == Some(pi)) {
                // A comment in a thread (a reply, one that has replies, or a resolved one) is named, so that a reply can name
                // it as Writer does (loext:parent-name), and covers its paragraph; other comments are written as before.
                if threaded[k] {
                    anns.push_str(&format!("<office:annotation office:name=\"__Annotation__{k}\" xmlns:loext=\"{LOEXT}\""));
                    if let Some(p) = c.parent {
                        anns.push_str(&format!(" loext:parent-name=\"__Annotation__{p}\""));
                    }
                    if c.done {
                        anns.push_str(" loext:resolved=\"true\"");
                    }
                    anns.push_str(&format!("><dc:creator>{}</dc:creator>", esc(&c.author)));
                    ann_ends.push_str(&format!("<office:annotation-end office:name=\"__Annotation__{k}\"/>"));
                } else {
                    anns.push_str(&format!("<office:annotation><dc:creator>{}</dc:creator>", esc(&c.author)));
                }
                if !kt::blank(&c.date) {
                    anns.push_str(&format!("<dc:date>{}</dc:date>", esc(&c.date)));
                }
                for line in c.text.split('\n') {
                    anns.push_str(&format!("<text:p>{}</text:p>", esc(line)));
                }
                anns.push_str("</office:annotation>");
            }
            let style_name = w.p_name(&m, &p, Some(pi));
            let bookmarks = w.bookmarks_xml(&m, pi);
            let runs = w.runs_xml(&m, &p);
            let outline = if level > 0 { format!(" text:outline-level=\"{level}\"") } else { String::new() };
            let x = format!("<{tag} text:style-name=\"{style_name}\"{outline}>{bookmarks}{anns}{runs}{ann_ends}</{tag}>");
            if w.open.is_some() {
                let start = if p.style == PStyle::Number && p.start > 0 { format!(" text:start-value=\"{}\"", p.start) } else { String::new() };
                w.body.push_str(&format!("<text:list-item{start}>{x}"));
                w.item_open[w.depth as usize] = true;
            } else {
                w.body.push_str(&x);
            }
        }
        if p.section_break && section_count > 1 {
            w.close_list();
            w.body.push_str("</text:section>");
            if pi < m.paras.len() - 1 {
                w.page = pages.get(sect_no).unwrap_or(&lk.page).clone();
                sect_no += 1;
                w.body.push_str(&format!("<text:section text:name=\"Section{sect_no}\" text:style-name=\"Sect{sect_no}\">"));
            }
        }
    }
    w.close_list();
    if section_count > 1 && m.paras.last().map_or(false, |p| !p.section_break) {
        w.body.push_str("</text:section>");
    }
    let mut auto = String::new();
    for ((parent, master, props), name) in &w.p_styles {
        auto.push_str(&format!("<style:style style:name=\"{name}\" style:family=\"paragraph\" style:parent-style-name=\"{parent}\""));
        if !master.is_empty() {
            auto.push_str(&format!(" style:master-page-name=\"{master}\""));
        }
        auto.push_str(&format!(">{props}</style:style>"));
    }
    for (props, name) in &w.t_styles {
        auto.push_str(&format!("<style:style style:name=\"{name}\" style:family=\"text\">{props}</style:style>"));
    }
    for (props, name) in &w.g_styles {
        auto.push_str(&format!("<style:style style:name=\"{name}\" style:family=\"graphic\">{props}</style:style>"));
    }
    for (props, name) in &w.c_styles {
        auto.push_str(&format!("<style:style style:name=\"{name}\" style:family=\"table-cell\">{props}</style:style>"));
    }
    if section_count > 1 {
        for k in 1..=section_count {
            auto.push_str(&format!(
                "<style:style style:name=\"Sect{k}\" style:family=\"section\"><style:section-properties text:dont-balance-text-columns=\"false\"/></style:style>"
            ));
        }
    }
    auto.push_str("<style:style style:name=\"CellP\" style:family=\"paragraph\" style:parent-style-name=\"Standard\"><style:paragraph-properties fo:margin-top=\"0pt\" fo:margin-bottom=\"0pt\" fo:line-height=\"100%\"/></style:style>");
    // Each table spans the text width; its columns keep the widths they had in the file.
    for (i, (_, fractions)) in w.tables.iter().enumerate() {
        let tn = format!("Table{}", i + 1);
        auto.push_str(&format!("<style:style style:name=\"{tn}\" style:family=\"table\""));
        if !w.table_masters[i].is_empty() {
            auto.push_str(&format!(" style:master-page-name=\"{}\"", w.table_masters[i]));
        }
        auto.push_str(&format!(
            "><style:table-properties style:width=\"{}\" table:align=\"margins\"/></style:style>",
            n_pt(w.table_pages[i])
        ));
        for (k, f) in fractions.iter().enumerate() {
            auto.push_str(&format!(
                "<style:style style:name=\"{tn}.{k}\" style:family=\"table-column\"><style:table-column-properties style:column-width=\"{}\" style:rel-column-width=\"{}*\"/></style:style>",
                n_pt(w.table_pages[i] * f),
                kt::round(f * 65535.0)
            ));
        }
    }
    let level_props = |l: i32| {
        format!(
            "<style:list-level-properties text:list-level-position-and-space-mode=\"label-alignment\"><style:list-level-label-alignment text:label-followed-by=\"listtab\" fo:text-indent=\"-0.25in\" fo:margin-left=\"{}in\"/></style:list-level-properties>",
            kt::double(0.5 + 0.25 * l as f64)
        )
    };
    auto.push_str("<text:list-style style:name=\"LB\">");
    for l in 0..=lists::MAX {
        auto.push_str(&format!(
            "<text:list-level-style-bullet text:level=\"{}\" text:bullet-char=\"{}\">{}</text:list-level-style-bullet>",
            l + 1,
            esc(&doc.looks.bullet(l)),
            level_props(l)
        ));
    }
    auto.push_str("</text:list-style>");
    auto.push_str("<text:list-style style:name=\"LN\">");
    for l in 0..=lists::MAX {
        auto.push_str(&format!(
            "<text:list-level-style-number text:level=\"{}\" style:num-suffix=\".\" style:num-format=\"{}\">{}</text:list-level-style-number>",
            l + 1,
            ["1", "a", "i"][(l % 3) as usize],
            level_props(l)
        ));
    }
    auto.push_str("</text:list-style>");
    let body_font = lk.body().font;
    if !w.fonts.contains(&body_font) {
        w.fonts.push(body_font);
    }
    for f in &m.fonts {
        if !w.fonts.contains(&f.family) {
            w.fonts.push(f.family.clone());
        }
    }
    // A font that the document carries is a part of the package, named at the family it is a cut of.
    let faces: String = w
        .fonts
        .iter()
        .map(|f| {
            let cuts: String = m
                .fonts
                .iter()
                .enumerate()
                .filter(|(_, c)| c.family == *f)
                .map(|(i, c)| {
                    format!(
                        "<svg:font-face-uri loext:font-style=\"{}\" loext:font-weight=\"{}\" xlink:href=\"{}\" xlink:type=\"simple\"><svg:font-face-format svg:string=\"truetype\"/></svg:font-face-uri>",
                        if c.italic { "italic" } else { "normal" },
                        if c.bold { "bold" } else { "normal" },
                        font_part(i)
                    )
                })
                .collect();
            let src = if cuts.is_empty() { cuts } else { format!("<svg:font-face-src xmlns:loext=\"urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0\">{cuts}</svg:font-face-src>") };
            format!("<style:font-face style:name=\"{}\" svg:font-family=\"{}\">{src}</style:font-face>", esc(f), esc(f))
        })
        .collect();
    let endnote_style = if m.endnotes.is_empty() {
        ""
    } else {
        "<style:style style:name=\"Endnote\" style:family=\"paragraph\" style:parent-style-name=\"Standard\"><style:text-properties fo:font-size=\"9pt\"/></style:style>"
    };
    let line_nums = pages.iter().find(|p| p.line_numbers).map_or(String::new(), |p| {
        format!(
            "<text:linenumbering-configuration text:number-lines=\"true\" text:increment=\"{}\" text:restart-on-page=\"{}\" style:num-format=\"1\" text:number-position=\"left\" text:offset=\"0.2in\"/>",
            p.line_step.max(1),
            p.line_restart
        )
    });
    let header_of = |s: usize| -> &str {
        if s == 0 {
            &m.header
        } else {
            m.sections.get(s - 1).map(|x| x.header.as_str()).unwrap_or(&m.header)
        }
    };
    let footer_of = |s: usize| -> &str {
        if s == 0 {
            &m.footer
        } else {
            m.sections.get(s - 1).map(|x| x.footer.as_str()).unwrap_or(&m.footer)
        }
    };
    let any_header = !kt::blank(&m.header) || (m.first_page && !kt::blank(&m.first_header)) || (m.even_odd && !kt::blank(&m.even_header)) || (1..section_count).any(|s| !kt::blank(header_of(s)));
    let any_footer = !kt::blank(&m.footer) || (m.first_page && !kt::blank(&m.first_footer)) || (m.even_odd && !kt::blank(&m.even_footer)) || (1..section_count).any(|s| !kt::blank(footer_of(s)));
    // Each kind of page has one layout; sections with the same page use it together.
    let mut kinds: Vec<&PageSetup> = Vec::new();
    for p in &pages {
        if !kinds.contains(&p) {
            kinds.push(p);
        }
    }
    let layout_of = |s: usize| format!("pm{}", pages.get(s).and_then(|p| kinds.iter().position(|k| *k == p)).unwrap_or(0) + 1);
    let mut section_masters = String::new();
    for s in 1..section_count {
        section_masters.push_str(&format!(
            "<style:master-page style:name=\"VofficeSection{}\" style:page-layout-name=\"{}\">{}{}</style:master-page>",
            s + 1,
            layout_of(s),
            hf_xml("header", header_of(s), false),
            hf_xml("footer", footer_of(s), false)
        ));
    }
    // The first-page and left-page (even pages) parts have to follow their plain one, so a blank header is still written when
    // only the first or the even pages have one.
    let hf_part = |tag: &str, text: &str, first: &str, left: &str| -> String {
        if !m.first_page && !m.even_odd {
            hf_xml(tag, text, false)
        } else if kt::blank(text) && (!m.first_page || kt::blank(first)) && (!m.even_odd || kt::blank(left)) {
            String::new()
        } else {
            let mut x = hf_xml(tag, text, true);
            if m.even_odd {
                x.push_str(&hf_xml(&format!("{tag}-left"), left, true));
            }
            if m.first_page {
                x.push_str(&hf_xml(&format!("{tag}-first"), first, true));
            }
            x
        }
    };
    let layouts: String = (1..)
        .zip(&kinds)
        .map(|(n, pg)| {
            format!(
                "<style:page-layout style:name=\"pm{n}\"><style:page-layout-properties fo:page-width=\"{}\" fo:page-height=\"{}\" fo:margin-top=\"{}\" fo:margin-bottom=\"{}\" fo:margin-left=\"{}\" fo:margin-right=\"{}\"{}>{}</style:page-layout-properties>{}{}</style:page-layout>",
                n_pt(pg.w),
                n_pt(pg.h),
                n_pt(pg.top),
                n_pt(pg.bottom),
                n_pt(pg.left),
                n_pt(pg.right),
                if pg.color != 0 { format!(" fo:background-color=\"{}\"", c_hex(pg.color)) } else { String::new() },
                if pg.cols > 1 {
                    format!("<style:columns fo:column-count=\"{}\" fo:column-gap=\"{}\"/>", pg.cols, n_pt(pg.col_gap))
                } else {
                    String::new()
                },
                if any_header {
                    "<style:header-style><style:header-footer-properties fo:min-height=\"0pt\" fo:margin-bottom=\"6pt\"/></style:header-style>"
                } else {
                    ""
                },
                if any_footer {
                    "<style:footer-style><style:header-footer-properties fo:min-height=\"0pt\" fo:margin-top=\"6pt\"/></style:footer-style>"
                } else {
                    ""
                },
            )
        })
        .collect();
    let styles_xml = format!(
        "{HDR}<office:document-styles {NS}><office:font-face-decls>{faces}</office:font-face-decls><office:styles>\
<style:default-style style:family=\"paragraph\">{}</style:default-style>{named}\
<style:style style:name=\"HeaderFooter\" style:family=\"paragraph\" style:parent-style-name=\"Standard\"><style:paragraph-properties fo:text-align=\"center\"/><style:text-properties fo:font-size=\"9pt\"/></style:style>\
<style:style style:name=\"Footnote\" style:family=\"paragraph\" style:parent-style-name=\"Standard\"><style:text-properties fo:font-size=\"9pt\"/></style:style>{endnote_style}{line_nums}</office:styles>\
<office:automatic-styles>{layouts}</office:automatic-styles>\
<office:master-styles><style:master-page style:name=\"Standard\" style:page-layout-name=\"pm1\">{}{}</style:master-page>{section_masters}</office:master-styles></office:document-styles>",
        w.text_props(Some(&lk.body().font.clone()), lk.body().size_pt, 0, None, None, false, false, 0, 0, 0, 0.0, false),
        hf_part("header", &m.header, &m.first_header, &m.even_header),
        hf_part("footer", &m.footer, &m.first_footer, &m.even_footer),
    );
    let xml = format!(
        "{HDR}<office:document-content {NS}><office:font-face-decls>{faces}</office:font-face-decls><office:automatic-styles>{auto}</office:automatic-styles><office:body><office:text>{}</office:text></office:body></office:document-content>",
        w.body
    );
    zip_odf("application/vnd.oasis.opendocument.text", &xml, Some(&styles_xml), &w.pictures, &m.fonts)
}

/// Where font `i` of the document goes in the package.
fn font_part(i: usize) -> String {
    format!("Fonts/font{}.ttf", i + 1)
}

fn named_style(w: &mut Writer, named: &mut String, name: &str, disp: &str, l: &Look) {
    named.push_str(&format!(
        "<style:style style:name=\"{name}\" style:display-name=\"{}\" style:family=\"paragraph\" style:parent-style-name=\"Standard\">",
        esc(disp)
    ));
    named.push_str(&with_numbers(with_keeps(w.para_props(l, l.align.max(0), l.before, l.after, l.line, 0.0, 0.0, false, false), look_keeps(l, w.keeps_used)), l.no_line_numbers));
    named.push_str(&w.text_props(Some(&l.font.clone()), l.size_pt, l.color, Some(l.bold), Some(l.italic), false, false, 0, 0, 0, 0.0, false));
    named.push_str("</style:style>");
}

/// The name of style `key` in `list` (P1, T3, ...), added at the end when it is new. `index` finds it in constant time.
fn intern<K: Clone + Eq + std::hash::Hash>(list: &mut Vec<(K, String)>, index: &mut HashMap<K, usize>, key: K, prefix: char) -> String {
    if let Some(&i) = index.get(&key) {
        return list[i].1.clone();
    }
    let name = format!("{prefix}{}", list.len() + 1);
    index.insert(key.clone(), list.len());
    list.push((key, name.clone()));
    name
}

fn write_table(w: &mut Writer, m: &Doc, pi: usize, t: &Table) {
    let tn = format!("Table{}", w.tables.len() + 1);
    w.tables.push((t.col_count(), t.fractions()));
    w.table_pages.push(w.page.text_width());
    w.table_masters.push(w.section_start.get(&pi).map(|s| format!("VofficeSection{}", s + 1)).unwrap_or_default());
    let bookmarks = w.bookmarks_xml(m, pi);
    w.body.push_str(&bookmarks); // between blocks: it belongs to the table that follows
    w.body.push_str(&format!("<table:table table:name=\"{tn}\" table:style-name=\"{tn}\">"));
    for k in 0..t.col_count() {
        w.body.push_str(&format!("<table:table-column table:style-name=\"{tn}.{k}\"/>"));
    }
    // Spans, covered cells, shading and text direction by cell, found once: a search for each cell of a table with
    // 50,000 rows took seconds. The first entry for a cell wins, as the search did.
    let (n_rows, n_cols) = (t.rows.len(), t.col_count());
    let mut span_at: HashMap<(u32, u32), (u32, u32)> = HashMap::new();
    let mut covered_set: std::collections::HashSet<(usize, usize)> = std::collections::HashSet::new();
    for &((sr, sc), (rs, cs)) in &t.spans {
        span_at.entry((sr, sc)).or_insert((rs, cs));
        let (sr, sc) = (sr as usize, sc as usize);
        for r in sr..(sr + rs as usize).min(n_rows) {
            for c in sc..(sc + cs as usize).min(n_cols) {
                if r != sr || c != sc {
                    covered_set.insert((r, c));
                }
            }
        }
    }
    let mut shade_at: HashMap<(u32, u32), i32> = HashMap::new();
    for &(key, v) in &t.shading {
        shade_at.entry(key).or_insert(v);
    }
    let mut dir_at: HashMap<(u32, u32), i32> = HashMap::new();
    for &(key, v) in &t.text_dir {
        dir_at.entry(key).or_insert(v);
    }
    let mut va_at: HashMap<(u32, u32), i32> = HashMap::new();
    for &(key, v) in &t.v_align {
        va_at.entry(key).or_insert(v);
    }
    let covered = |ri: usize, k: usize| covered_set.contains(&(ri, k));
    for (ri, row) in t.rows.iter().enumerate() {
        if ri == 0 && t.repeat_header {
            w.body.push_str("<table:table-header-rows>");
        }
        w.body.push_str("<table:table-row>");
        for k in 0..n_cols {
            let at = (ri as u32, k as u32);
            if covered(ri, k) {
                let cn = w.cell_name(t, shade_at.get(&at).copied(), dir_at.get(&at).copied(), None);
                w.body.push_str(&format!("<table:covered-table-cell table:style-name=\"{cn}\"><text:p text:style-name=\"CellP\"/></table:covered-table-cell>"));
                continue;
            }
            let (rs, cs) = span_at.get(&at).copied().unwrap_or((1, 1));
            let cn = w.cell_name(t, shade_at.get(&at).copied(), dir_at.get(&at).copied(), va_at.get(&at).copied());
            w.body.push_str(&format!("<table:table-cell table:style-name=\"{cn}\" office:value-type=\"string\""));
            if rs > 1 {
                w.body.push_str(&format!(" table:number-rows-spanned=\"{rs}\""));
            }
            if cs > 1 {
                w.body.push_str(&format!(" table:number-columns-spanned=\"{cs}\""));
            }
            w.body.push('>');
            // A cell keeps its own paragraphs' look while its text is unchanged; an edited cell is plain text.
            let rich: Option<Vec<Para>> = t
                .rich_at(ri, k)
                .map(|ps| ps.iter().filter(|cp| cp.image.is_none() && cp.table.is_none() && cp.text_box.is_none()).cloned().collect());
            match rich {
                Some(ps) => {
                    for cp in &ps {
                        let pn = w.p_name(m, cp, None);
                        let runs = w.runs_xml(m, cp);
                        w.body.push_str(&format!("<text:p text:style-name=\"{pn}\">{runs}</text:p>"));
                    }
                }
                None => {
                    let cell_para = Para::text_para(PStyle::Body, row.get(k).map(|s| s.as_str()).unwrap_or(""));
                    let runs = w.runs_xml(m, &cell_para);
                    w.body.push_str(&format!("<text:p text:style-name=\"CellP\">{runs}</text:p>"));
                }
            }
            w.body.push_str("</table:table-cell>");
        }
        w.body.push_str("</table:table-row>");
        if ri == 0 && t.repeat_header {
            w.body.push_str("</table:table-header-rows>");
        }
    }
    w.body.push_str("</table:table>");
}

fn write_image(w: &mut Writer, m: &Doc, pi: usize, p: &Para, im: &Image) {
    let path = format!("Pictures/image{}.{}", w.pictures.len() + 1, im.ext);
    w.pictures.push((path.clone(), im.bytes.clone()));
    let text_width = w.page.text_width();
    let width = text_width * im.frac;
    let rotation = ((im.rotation % 360) + 360) % 360;
    // Displayed aspect (width/height) after cropping; a quarter turn swaps it.
    let aspect = {
        let a = (im.w as f32 * (1.0 - im.crop_l - im.crop_r)) / (im.h as f32 * (1.0 - im.crop_t - im.crop_b)).max(1.0);
        if rotation % 180 == 90 {
            1.0 / a
        } else {
            a
        }
    };
    let height = width / aspect.max(0.01);
    let cropped = im.crop_l > 0.0 || im.crop_t > 0.0 || im.crop_r > 0.0 || im.crop_b > 0.0;
    let pct = |v: f32| format!("{}%", kt::fixed((v * 100.0) as f64, 2));
    let mut gp = String::from("<style:graphic-properties");
    if cropped {
        gp.push_str(&format!(" fo:clip=\"rect({} {} {} {})\"", pct(im.crop_t), pct(im.crop_r), pct(im.crop_b), pct(im.crop_l)));
    }
    // style:wrap names the side the text runs on: a picture floated left wraps text on its right.
    match im.wrap {
        1 => gp.push_str(" style:wrap=\"right\" style:horizontal-pos=\"left\""),
        2 => gp.push_str(" style:wrap=\"left\" style:horizontal-pos=\"right\""),
        3 => gp.push_str(" style:wrap=\"run-through\" style:run-through=\"background\" style:horizontal-pos=\"center\""),
        4 => gp.push_str(" style:wrap=\"run-through\" style:run-through=\"foreground\" style:horizontal-pos=\"center\""),
        _ => {}
    }
    if im.wrap != 0 {
        gp.push_str(" style:horizontal-rel=\"paragraph\" style:vertical-pos=\"top\" style:vertical-rel=\"paragraph\"");
    }
    gp.push_str("/>");
    let gs = if cropped || im.wrap != 0 {
        format!(" draw:style-name=\"{}\"", w.g_name(gp))
    } else {
        String::new()
    };
    let anchor = if im.wrap == 0 { "as-char" } else { "paragraph" };
    let pos = if im.wrap == 0 {
        String::new()
    } else {
        format!(" svg:x=\"{}\" svg:y=\"0pt\"", n_pt(if im.wrap == 2 { (text_width - width).max(0.0) } else { 0.0 }))
    };
    let rot = if rotation != 0 {
        format!(" draw:transform=\"rotate({})\"", kt::fixed((rotation as f64).to_radians(), 6))
    } else {
        String::new()
    };
    let pn = w.p_name(m, p, Some(pi));
    let bookmarks = w.bookmarks_xml(m, pi);
    w.body.push_str(&format!(
        "<text:p text:style-name=\"{pn}\">{bookmarks}<draw:frame draw:name=\"Picture {}\"{gs} text:anchor-type=\"{anchor}\"{pos} svg:width=\"{}\" svg:height=\"{height}\"{rot}><draw:image xlink:href=\"{path}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/></draw:frame></text:p>",
        w.pictures.len(),
        n_pt(width),
        height = n_pt(height),
    ));
}

fn write_text_box(w: &mut Writer, m: &Doc, pi: usize, p: &Para, tb: &TextBox) {
    let width = w.page.text_width() * 0.6;
    let lines: Vec<&str> = tb.text.split('\n').collect();
    let height = (lines.len() as f32 * 18.0 + 12.0).max(if tb.shape == 2 { 72.0 } else { 36.0 });
    let mut gp = String::from("<style:graphic-properties");
    if tb.fill != 0 {
        gp.push_str(&format!(" draw:fill=\"solid\" draw:fill-color=\"{}\"", c_hex(tb.fill)));
    } else {
        gp.push_str(" draw:fill=\"none\"");
    }
    gp.push_str(" draw:stroke=\"solid\" svg:stroke-color=\"#000000\"");
    if tb.shape == 1 {
        gp.push_str(" draw:corner-radius=\"0.2in\"");
    }
    gp.push_str("/>");
    let gs = w.g_name(gp);
    let paras_xml: String = lines.iter().map(|line| format!("<text:p text:style-name=\"Standard\">{}</text:p>", esc(line))).collect();
    // A rectangle (rounded or not) is a frame with a text box; an oval and a line keep their own shape element
    // (a shape holds its paragraphs directly, a frame holds them in a text box).
    let shape = match tb.shape {
        2 => format!(
            "<draw:ellipse draw:style-name=\"{gs}\" text:anchor-type=\"as-char\" svg:x=\"0pt\" svg:y=\"0pt\" svg:width=\"{}\" svg:height=\"{}\">{paras_xml}</draw:ellipse>",
            n_pt(width),
            n_pt(height)
        ),
        3 => format!(
            "<draw:line draw:style-name=\"{gs}\" text:anchor-type=\"as-char\" svg:x1=\"0pt\" svg:y1=\"0pt\" svg:x2=\"{}\" svg:y2=\"0pt\"/>",
            n_pt(width)
        ),
        _ => format!(
            "<draw:frame draw:style-name=\"{gs}\" text:anchor-type=\"as-char\" svg:width=\"{}\" svg:height=\"{}\"><draw:text-box>{paras_xml}</draw:text-box></draw:frame>",
            n_pt(width),
            n_pt(height)
        ),
    };
    let pn = w.p_name(m, p, Some(pi));
    let bookmarks = w.bookmarks_xml(m, pi);
    w.body.push_str(&format!("<text:p text:style-name=\"{pn}\">{bookmarks}{shape}</text:p>"));
}

/// Writes a package keeping entry order; "mimetype" must be first and STORED (`Odf.writeOdfPackage`).
pub fn write_package(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflated = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    // Writing to memory fails only for a name the zip format refuses (a second part with the same name): that part is
    // left out, the way the readers keep only the first part of a name.
    if let Some((_, mb)) = entries.iter().find(|(k, _)| k == "mimetype") {
        if z.start_file("mimetype", stored).is_ok() {
            let _ = z.write_all(mb);
        }
    }
    for (k, v) in entries {
        if k != "mimetype" && z.start_file(k, deflated).is_ok() {
            let _ = z.write_all(v);
        }
    }
    z.finish().map(Cursor::into_inner).unwrap_or_default()
}

fn zip_odf(mime: &str, content_xml: &str, styles_xml: Option<&str>, pictures: &[(String, Vec<u8>)], fonts: &[DocFont]) -> Vec<u8> {
    let mut manifest = format!(
        "<manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"{mime}\"/><manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/>"
    );
    if styles_xml.is_some() {
        manifest.push_str("<manifest:file-entry manifest:full-path=\"styles.xml\" manifest:media-type=\"text/xml\"/>");
    }
    for (path, _) in pictures {
        let ext = path.rsplit('.').next().unwrap_or("");
        manifest.push_str(&format!("<manifest:file-entry manifest:full-path=\"{path}\" manifest:media-type=\"image/{ext}\"/>"));
    }
    for i in 0..fonts.len() {
        manifest.push_str(&format!("<manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"application/x-font-ttf\"/>", font_part(i)));
    }
    let mut entries: Vec<(String, Vec<u8>)> = vec![
        ("mimetype".into(), mime.as_bytes().to_vec()),
        (
            "META-INF/manifest.xml".into(),
            format!("{HDR}<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.2\">{manifest}</manifest:manifest>").into_bytes(),
        ),
        ("content.xml".into(), content_xml.as_bytes().to_vec()),
    ];
    if let Some(styles) = styles_xml {
        entries.push(("styles.xml".into(), styles.as_bytes().to_vec()));
    }
    for (path, bytes) in pictures {
        entries.push((path.clone(), bytes.clone()));
    }
    for (i, f) in fonts.iter().enumerate() {
        entries.push((font_part(i), f.data.clone()));
    }
    write_package(&entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn corpus(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/tests/fixtures/corpus/{name}", env!("CARGO_MANIFEST_DIR"))).expect("corpus file")
    }

    fn complex(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/tests/fixtures/complex/{name}", env!("CARGO_MANIFEST_DIR"))).expect("complex file")
    }

    fn texts(d: &Doc) -> Vec<String> {
        d.paras.iter().map(|p| p.text()).collect()
    }

    /// The parts of a document a write/read round trip must keep, in a comparable form. (Style ids of automatic
    /// styles, picture width fractions and comment quotes are not among them: the Kotlin writer renumbers the
    /// first, rescales the second against the text width, and writes annotations without a quoted range.)
    fn shape(d: &Doc) -> Vec<String> {
        let mut out: Vec<String> = d
            .paras
            .iter()
            .map(|p| {
                if let Some(im) = &p.image {
                    format!(
                        "IMG {} rot{} wrap{} crop{:.2}/{:.2}/{:.2}/{:.2}",
                        im.ext, im.rotation, im.wrap, im.crop_l, im.crop_t, im.crop_r, im.crop_b
                    )
                } else if let Some(t) = &p.table {
                    let mut spans = t.spans.clone();
                    spans.sort();
                    let mut shading = t.shading.clone();
                    shading.sort();
                    let mut dir = t.text_dir.clone();
                    dir.sort();
                    // Covered cells are written empty with no shading of their own, whatever the file held there.
                    let covered = |r: usize, c: usize| {
                        t.spans.iter().any(|((sr, sc), (rs, cs))| {
                            (*sr as usize != r || *sc as usize != c) && r >= *sr as usize && r < *sr as usize + *rs as usize && c >= *sc as usize && c < *sc as usize + *cs as usize
                        })
                    };
                    let rows: Vec<Vec<String>> = t
                        .rows
                        .iter()
                        .enumerate()
                        .map(|(r, row)| row.iter().enumerate().map(|(c, text)| if covered(r, c) { String::new() } else { text.clone() }).collect())
                        .collect();
                    shading.retain(|((r, c), _)| !covered(*r as usize, *c as usize));
                    dir.retain(|((r, c), _)| !covered(*r as usize, *c as usize));
                    format!(
                        "TABLE {:?} borders{} repeat{} pad{:.0} border{} spans{spans:?} shading{shading:?} dir{dir:?} widths{:?}",
                        rows,
                        t.borders,
                        t.repeat_header,
                        t.cell_pad,
                        t.border_style,
                        t.fractions().iter().map(|f| format!("{f:.2}")).collect::<Vec<_>>()
                    )
                } else if let Some(tb) = &p.text_box {
                    format!("BOX shape{} fill{:x} {:?}", tb.shape, tb.fill, tb.text)
                } else {
                    format!(
                        "{:?} {:?} align{} level{} pb{} sb{} dc{} ind{:.0} first{:.0}",
                        p.style, p.text(), p.align, p.level, p.page_break, p.section_break, p.drop_cap, p.indent, p.first_line
                    )
                }
            })
            .collect();
        out.push(format!("header{:?} footer{:?} first{} {:?} {:?}", d.header, d.footer, d.first_page, d.first_header, d.first_footer));
        out.push(format!("footnotes{:?}", d.footnotes));
        out.push(format!(
            "comments{:?}",
            d.comments.iter().map(|c| (c.author.clone(), c.date.clone(), c.text.clone(), c.para)).collect::<Vec<_>>()
        ));
        out.push(format!("bookmarks{:?}", d.bookmarks.iter().map(|b| (b.name.clone(), b.para)).collect::<Vec<_>>()));
        out.push(format!("sections{:?}", d.sections.iter().map(|s| (s.header.clone(), s.footer.clone())).collect::<Vec<_>>()));
        let pg = &d.looks.page;
        out.push(format!(
            "page{:.0}x{:.0} m{:.0}/{:.0}/{:.0}/{:.0} cols{} gap{:.0} lines{}",
            pg.w, pg.h, pg.left, pg.right, pg.top, pg.bottom, pg.cols, pg.col_gap, pg.line_numbers
        ));
        for s in [PStyle::Body, PStyle::Title, PStyle::H1, PStyle::H2, PStyle::H3, PStyle::Subtitle, PStyle::H4, PStyle::H5, PStyle::H6, PStyle::Quote, PStyle::Code] {
            if let Some(l) = d.looks.style(s) {
                out.push(format!(
                    "look{s:?} {} {:.1} {:x} b{} i{} before{:.1} after{:.1} line{:.2} align{} rule{:x} ctx{}",
                    // Colour 0 (automatic) is written as no colour, so it reads back as the body colour: black here.
                    l.font, l.size_pt, if l.color == 0xFF000000u32 as i32 { 0 } else { l.color }, l.bold, l.italic, l.before, l.after, l.line, l.align.max(0), l.rule_below, l.contextual
                ));
            }
        }
        out
    }

    fn round_trip(data: &[u8]) -> (Doc, Doc) {
        let doc = read(data, false).expect("read");
        let back = read(&write(&doc), false).expect("re-read written odt");
        let (a, b) = (shape(&doc), shape(&back));
        let diff: Vec<String> = a
            .iter()
            .zip(&b)
            .enumerate()
            .filter(|(_, (x, y))| x != y)
            .map(|(i, (x, y))| format!("[{i}] {x}  !=  {y}"))
            .chain(a.iter().skip(b.len()).map(|x| format!("only before: {x}")))
            .chain(b.iter().skip(a.len()).map(|y| format!("only after: {y}")))
            .collect();
        assert!(diff.is_empty(), "round trip keeps the document:\n{}", diff.join("\n"));
        (doc, back)
    }

    #[test]
    fn each_section_keeps_its_page() {
        let png = png_bytes(40, 20);
        let page = |w: f32, h: f32, left: f32| PageSetup { w, h, left, ..PageSetup::default() };
        let mut end = Para::new(PStyle::Body, vec![Run::plain("tall")]);
        end.section_break = true;
        end.section_page = Some(std::sync::Arc::new(page(612.0, 792.0, 90.0)));
        let mut pic = Para { image: Image::from_raw(png, 0.5), ..Default::default() };
        pic.section_break = true;
        pic.section_page = Some(std::sync::Arc::new(PageSetup { cols: 2, col_gap: 20.0, ..page(792.0, 612.0, 50.0) }));
        let mut d = Doc::new(vec![end, pic, Para::new(PStyle::Body, vec![Run::plain("last")])], Looks::default_looks());
        d.looks.page = page(595.0, 842.0, 60.0);
        let pages = d.section_pages();
        for _ in 0..3 {
            d = read(&write(&d), false).unwrap();
            assert_eq!(d.section_pages(), pages);
            let f = d.paras.iter().find_map(|p| p.image.as_ref()).unwrap().frac;
            assert!((f - 0.5).abs() < 0.001, "{f}");
        }
    }

    #[test]
    fn corpus_odt_round_trips() {
        for name in ["report.odt", "comments.odt", "hf-notes.odt", "report.fodt"] {
            round_trip(&corpus(name));
        }
        for name in ["complex.odt", "complex.fodt"] {
            round_trip(&complex(name));
        }
    }

    #[test]
    fn corpus_report() {
        let (doc, _) = round_trip(&corpus("report.odt"));
        assert_eq!(doc.paras[0].style, PStyle::Title);
        assert_eq!(doc.paras[0].text(), "Quarterly report");
        let all = texts(&doc).join("\n");
        assert!(all.contains("हिंदी पाठ"), "unicode text: {all}");
        assert!(doc.paras.iter().any(|p| p.style == PStyle::Bullet && p.text() == "First bullet"));
        assert!(doc.paras.iter().any(|p| p.style == PStyle::Number && p.text() == "Step one"));
        let table = doc.paras.iter().find_map(|p| p.table.as_ref()).expect("table");
        assert!(table.rows.iter().flatten().any(|c| c == "Pens"), "table cells: {:?}", table.rows);
        assert!(doc.paras.iter().any(|p| p.image.is_some()), "picture");
        assert!(doc.paras.iter().any(|p| p.page_break && p.text() == "Second page"), "page break before Second page");
        let bold = doc.paras.iter().flat_map(|p| &p.runs).find(|r| r.text == "bold").expect("bold run");
        assert!(bold.b);
    }

    #[test]
    fn corpus_comments_and_tracked_changes() {
        let doc = read(&corpus("comments.odt"), false).unwrap();
        assert_eq!(doc.comments.len(), 1);
        let c = &doc.comments[0];
        assert_eq!(c.author, "Asha Rao");
        assert_eq!(c.text, "Please check the travel line.");
        assert_eq!(c.quote, "The budget needs review before Friday.");
        assert!(doc.paras[c.para.unwrap()].text().starts_with("The budget"));
        assert_eq!(doc.tracked_changes, 2);
        // Shown accepted: the insertion is in, the deletion is out.
        assert!(texts(&doc).contains(&"Second paragraph kept added".to_string()), "{:?}", texts(&doc));
        let rejected = read(&corpus("comments.odt"), true).unwrap();
        assert_eq!(rejected.tracked_changes, 2);
        // LibreOffice stored the deleted text as "removed" (it dropped the leading space converting the sample).
        assert!(texts(&rejected).contains(&"Second paragraph keptremoved".to_string()), "{:?}", texts(&rejected));
    }

    #[test]
    fn corpus_header_footer_footnote() {
        let doc = read(&corpus("hf-notes.odt"), false).unwrap();
        assert_eq!(doc.header, "Acme Ltd — Confidential");
        assert_eq!(doc.footer, "Page {PAGE}");
        assert_eq!(doc.footnotes, vec!["A footnote from LibreOffice.".to_string()]);
        assert!(texts(&doc).contains(&"Body text¹ here.".to_string()), "{:?}", texts(&doc));
    }

    #[test]
    fn complex_odt_and_fodt() {
        for name in ["complex.odt", "complex.fodt"] {
            let (doc, _) = round_trip(&complex(name));
            let all = texts(&doc).join("\n");
            for marker in [
                "COMPLEX-ODT-TITLE",
                "COMPLEX-ODT-H1",
                "COMPLEX-ODT-LINK",
                "COMPLEX-ODT-LIST-0-0",
                "COMPLEX-ODT-CELL",
                "COMPLEX-ODT-SPAN",
                "COMPLEX-ODT-CAPTION",
                "COMPLEX-ODT-FILLER-79",
                "नमस्ते",
            ] {
                assert!(all.contains(marker) || doc.paras.iter().any(|p| p.table.as_ref().map_or(false, |t| t.rows.iter().flatten().any(|c| c.contains(marker)))), "{name} contains {marker}");
            }
            assert!(doc.paras.iter().any(|p| p.image.is_some()), "{name} picture");
            assert!(doc.footnotes.iter().any(|f| f.contains("COMPLEX-ODT-FOOTNOTE-TEXT")), "{name} footnote");
            assert!(doc.paras.iter().flat_map(|p| &p.runs).any(|r| r.link.is_some()), "{name} hyperlink");
        }
    }

    #[test]
    fn a_picture_keeps_its_size_through_many_saves() {
        // The reader measured with another page width than the writer, so each save made the picture 6 % smaller.
        let p = Para { image: Image::from_raw(png_bytes(40, 20), 0.37), ..Default::default() };
        let mut d = Doc::new(vec![p], Looks::default_looks());
        d.looks.page = PageSetup { w: 612.0, h: 792.0, left: 40.0, right: 40.0, ..PageSetup::default() };
        for _ in 0..4 {
            d = read(&write(&d), false).unwrap();
            let f = d.paras.iter().find_map(|p| p.image.as_ref()).unwrap().frac;
            assert!((f - 0.37).abs() < 0.001, "{f}");
        }
    }

    fn png_bytes(w: u32, h: u32) -> Vec<u8> {
        let mut b = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
        b.extend_from_slice(b"IHDR");
        b.extend_from_slice(&w.to_be_bytes());
        b.extend_from_slice(&h.to_be_bytes());
        b.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        b
    }

    #[test]
    fn written_package_has_mimetype_first_and_stored() {
        let doc = Doc::new(vec![Para::text_para(PStyle::Body, "Hi")], Looks::default_looks());
        let bytes = write(&doc);
        assert_eq!(&bytes[0..4], b"PK\x03\x04");
        assert_eq!(&bytes[8..10], &[0, 0], "first entry stored, not deflated");
        let name_len = u16::from_le_bytes([bytes[26], bytes[27]]) as usize;
        assert_eq!(&bytes[30..30 + name_len], b"mimetype");
        let mime = b"application/vnd.oasis.opendocument.text";
        assert_eq!(&bytes[30 + name_len..30 + name_len + mime.len()], mime);
        // write_package keeps entry order with mimetype first wherever it was given.
        let pkg = write_package(&[("content.xml".into(), b"<x/>".to_vec()), ("mimetype".into(), mime.to_vec())]);
        let name_len = u16::from_le_bytes([pkg[26], pkg[27]]) as usize;
        assert_eq!(&pkg[30..30 + name_len], b"mimetype");
    }

    #[test]
    fn rejects_non_documents() {
        assert!(read(b"not a document at all", false).is_err());
        assert!(read(b"<html><body>hi</body></html>", false).is_err());
        assert!(read(&write_package(&[("foo.txt".into(), b"hi".to_vec())]), false).is_err());
        assert!(read(b"", false).is_err());
    }

    #[test]
    fn full_document_round_trip() {
        let mut looks = Looks::default_looks();
        looks.by_style[0].1 = Look { font: "Georgia".into(), size_pt: 12.0, after: 6.0, line: 1.15, ..Look::default() };
        looks.by_id.push((
            "VofficeCustom:My Style".into(),
            Look { font: "Georgia".into(), size_pt: 14.0, color: 0xFF123456u32 as i32, bold: true, before: 4.0, after: 4.0, line: 1.2, align: 1, ..Look::default() },
        ));
        looks.page = PageSetup { w: 612.0, h: 792.0, left: 54.0, right: 54.0, top: 60.0, bottom: 60.0, cols: 2, col_gap: 18.0, line_numbers: true, color: 0, ..Default::default() };
        let run = |text: &str, f: &dyn Fn(&mut Run)| {
            let mut r = Run::plain(text);
            f(&mut r);
            r
        };
        let mut paras: Vec<Para> = Vec::new();
        paras.push(Para::text_para(PStyle::Title, "The Title"));
        let mut custom = Para::text_para(PStyle::Body, "Custom styled");
        custom.style_id = Some("VofficeCustom:My Style".into());
        paras.push(custom);
        paras.push(Para::new(
            PStyle::Body,
            vec![
                Run::plain("plain "),
                run("bold", &|r| r.b = true),
                run(" italic", &|r| r.i = true),
                run(" wavy", &|r| {
                    r.u = true;
                    r.u_style = 3;
                }),
                run(" struck", &|r| r.strike = true),
                run(" marked", &|r| r.hl = 0xFFFFFF00u32 as i32),
                run(" sup", &|r| r.va = 1),
                run(" sub", &|r| r.va = 2),
                run(" spaced", &|r| r.spacing = 1.5),
                run(" caps", &|r| r.small_caps = true),
                run(" big red", &|r| {
                    r.size = 16.0;
                    r.color = 0xFFFF0000u32 as i32;
                    r.font = Some("Courier New".into());
                }),
                run(" link", &|r| r.link = Some("https://example.org/x".into())),
                Run::plain("  two  spaces\tand\nbreak"),
            ],
        ));
        let mut drop = Para::text_para(PStyle::Body, "Drop cap paragraph with indent.");
        drop.drop_cap = true;
        drop.indent = 36.0;
        drop.first_line = 18.0;
        drop.align = 3;
        paras.push(drop);
        for (style, level, text) in [
            (PStyle::Bullet, 0, "bullet a"),
            (PStyle::Bullet, 1, "bullet a.1"),
            (PStyle::Bullet, 2, "bullet a.1.i"),
            (PStyle::Bullet, 0, "bullet b"),
            (PStyle::Number, 0, "number 1"),
            (PStyle::Number, 1, "number 1.a"),
            (PStyle::Number, 0, "number 2"),
        ] {
            let mut p = Para::text_para(style, text);
            p.level = level;
            paras.push(p);
        }
        let mut table = Table::new(
            vec![
                vec!["Merged".into(), "".into(), "Head".into()],
                vec!["Rich".into(), "plain".into(), "cell".into()],
                vec!["a".into(), "b".into(), "c".into()],
            ],
            true,
            Some(vec![2.0, 1.0, 1.0]),
        );
        table.spans = vec![((0, 0), (1, 2))];
        table.shading = vec![((0, 2), 0xFFDDEBF7u32 as i32)];
        table.text_dir = vec![((2, 0), 1), ((2, 1), 2)];
        table.cell_pad = 7.0;
        table.border_style = 2;
        table.repeat_header = true;
        table.rich = vec![((1, 0), vec![Para::new(PStyle::Body, vec![run("Rich", &|r| r.b = true)])])];
        let mut table_para = Para::default();
        table_para.table = Some(table);
        paras.push(table_para);
        let mut image_para = Para::default();
        image_para.image = Some(Image {
            bytes: png_bytes(200, 100),
            ext: "png".into(),
            w: 200,
            h: 100,
            frac: 0.5,
            crop_l: 0.10,
            crop_t: 0.20,
            crop_r: 0.05,
            crop_b: 0.15,
            rotation: 90,
            wrap: 2,
        });
        paras.push(image_para);
        let mut caption = Para::new(PStyle::Body, vec![run("Figure 1", &|r| r.b = true), Run::plain(": a picture")]);
        caption.style_id = Some("Caption".into());
        caption.align = 1;
        paras.push(caption);
        for (shape, fill, text) in [(0, 0xFFFFE699u32 as i32, "boxed"), (1, 0, "rounded"), (2, 0, "oval"), (3, 0, "")] {
            let mut p = Para::default();
            p.text_box = Some(TextBox { text: text.into(), shape, fill });
            paras.push(p);
        }
        paras.push(Para::text_para(PStyle::Body, "A note¹ here."));
        let mut section_end = Para::text_para(PStyle::Body, "End of section one.");
        section_end.section_break = true;
        paras.push(section_end);
        let mut page_break = Para::text_para(PStyle::H1, "Section two heading");
        page_break.page_break = true;
        paras.push(page_break);
        paras.push(Para::text_para(PStyle::Quote, "A quote."));
        paras.push(Para::text_para(PStyle::Code, "code()"));
        // Tracked changes are accepted on the way out.
        paras.push(Para::new(
            PStyle::Body,
            vec![Run::plain("keep "), run("new", &|r| r.rev = 1), run("old", &|r| r.rev = 2), Run::plain(" end")],
        ));
        let mut doc = Doc::new(paras, looks);
        doc.header = "Head {PAGE} of {PAGES}".into();
        doc.footer = "Foot".into();
        doc.first_page = true;
        doc.first_header = "First head".into();
        doc.first_footer = "First foot".into();
        doc.footnotes = vec!["The footnote.".into()];
        doc.sections = vec![SectionProps { header: "Section two head".into(), footer: "Section two foot".into() }];
        doc.bookmarks = vec![Bookmark { name: "Figure_1".into(), para: Some(13) }];
        doc.comments = vec![Comment {
            author: "Me".into(),
            date: "2026-12-03T09:00:00Z".into(),
            text: "Looks good\nbut shorten it".into(),
            para: Some(2),
            quote: String::new(),
            ..Default::default()
        }];
        let back = read(&write(&doc), false).unwrap();
        assert_eq!(shape(&doc).len(), shape(&back).len(), "same paragraph count\n{:?}\n{:?}", texts(&doc), texts(&back));
        // Everything but the accepted tracked change and the picture fraction survives as-is.
        let mut expected = shape(&doc);
        let last = expected.iter().position(|e| e.contains("keep newold end")).expect("tracked-change paragraph");
        assert!(expected[last].contains("keep newold end"), "{}", expected[last]);
        expected[last] = expected[last].replace("keep newold end", "keep new end");
        assert_eq!(expected, shape(&back));
        assert_eq!(back.paras[1].style_id.as_deref(), Some("VofficeCustom:My Style"));
        assert_eq!(back.looks.id("VofficeCustom:My Style").map(|l| l.size_pt), Some(14.0));
        assert_eq!(back.paras[13].style_id.as_deref(), Some("Caption"));
        let runs = &back.paras[2].runs;
        let find = |t: &str| runs.iter().find(|r| r.text.contains(t)).unwrap_or_else(|| panic!("run {t:?} in {runs:?}"));
        assert!(find("bold").b && find("italic").i && find("wavy").u && find("wavy").u_style == 3);
        assert!(find("struck").strike && find("marked").hl != 0 && find("sup").va == 1 && find("sub").va == 2);
        assert_eq!(find("spaced").spacing, 1.5);
        assert!(find("caps").small_caps);
        assert_eq!(find("big red").size, 16.0);
        assert_eq!(find("link").link.as_deref(), Some("https://example.org/x"));
        assert!(back.paras[2].text().contains("  two  spaces\tand\nbreak"), "{:?}", back.paras[2].text());
        assert!(back.looks.page.line_numbers && back.looks.page.cols == 2);
        let rich = back.paras[11].table.as_ref().unwrap().rich_at(1, 0).expect("rich cell kept");
        assert!(rich[0].runs[0].b && rich[0].text() == "Rich");
    }

    #[test]
    fn flat_fodt_with_changes_comment_note_and_picture() {
        // A 1x1 PNG, as LibreOffice embeds it in a flat file.
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8Xw8AAwMCAO+ip1sAAAAASUVORK5CYII=";
        let fodt = format!(
            r##"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:dc="http://purl.org/dc/elements/1.1/" office:mimetype="application/vnd.oasis.opendocument.text" office:version="1.2">
<office:styles><style:style style:name="Standard" style:family="paragraph"><style:text-properties fo:font-size="11pt"/></style:style></office:styles>
<office:automatic-styles>
<style:style style:name="T1" style:family="text"><style:text-properties fo:font-weight="bold"/></style:style>
<text:list-style style:name="L1"><text:list-level-style-number text:level="1" style:num-format="1"/></text:list-style>
<style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" fo:margin-left="2cm" fo:margin-right="2cm" fo:margin-top="2cm" fo:margin-bottom="2cm"/></style:page-layout>
</office:automatic-styles>
<office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"><style:header><text:p>Flat head <text:page-number>1</text:page-number></text:p></style:header></style:master-page></office:master-styles>
<office:body><office:text>
<text:tracked-changes>
<text:changed-region text:id="i1"><text:insertion><office:change-info><dc:creator>Ravi</dc:creator></office:change-info></text:insertion></text:changed-region>
<text:changed-region text:id="d1"><text:deletion><office:change-info><dc:creator>Ravi</dc:creator></office:change-info><text:p>removed</text:p></text:deletion></text:changed-region>
</text:tracked-changes>
<text:h text:outline-level="2">Heading</text:h>
<text:p>keep <text:change-start text:change-id="i1"/>new<text:change-end text:change-id="i1"/> mid<text:change text:change-id="d1"/> end</text:p>
<text:p><office:annotation office:name="c1"><dc:creator>Ann</dc:creator><dc:date>2026-01-01T00:00:00</dc:date><text:p>Note text</text:p></office:annotation>quoted words<office:annotation-end office:name="c1"/> and <text:span text:style-name="T1">bold</text:span> <text:a xlink:href="#mark">jump</text:a><text:bookmark text:name="mark"/></text:p>
<text:p>An endnote<text:note text:note-class="endnote"><text:note-citation>i</text:note-citation><text:note-body><text:p>The endnote.</text:p></text:note-body></text:note> here.</text:p>
<text:list text:style-name="L1"><text:list-item><text:p>first</text:p><text:list><text:list-item><text:p>nested</text:p></text:list-item></text:list></text:list-item><text:list-item><text:p>second</text:p></text:list-item></text:list>
<text:p><draw:frame svg:width="2in" svg:height="1in" text:anchor-type="as-char"><draw:image><office:binary-data>{png}</office:binary-data></draw:image></draw:frame></text:p>
</office:text></office:body></office:document>"##
        );
        let doc = read(fodt.as_bytes(), false).unwrap();
        assert_eq!(doc.header, "Flat head {PAGE}");
        assert_eq!(doc.tracked_changes, 2);
        assert!(texts(&doc).contains(&"keep new mid end".to_string()), "{:?}", texts(&doc));
        let rejected = read(fodt.as_bytes(), true).unwrap();
        assert!(texts(&rejected).contains(&"keep  midremoved end".to_string()), "{:?}", texts(&rejected));
        assert_eq!(doc.paras[0].style, PStyle::H2);
        assert_eq!(doc.comments.len(), 1);
        assert_eq!(doc.comments[0].author, "Ann");
        assert_eq!(doc.comments[0].text, "Note text");
        assert_eq!(doc.comments[0].quote, "quoted words");
        assert_eq!(doc.endnotes, vec!["The endnote.".to_string()]);
        assert!(doc.footnotes.is_empty());
        assert!(texts(&doc).contains(&"An endnoteⁱ here.".to_string()), "{:?}", texts(&doc));
        assert_eq!(doc.bookmarks.len(), 1);
        assert_eq!(doc.bookmarks[0].name, "mark");
        let numbered: Vec<(String, i32)> = doc.paras.iter().filter(|p| p.style == PStyle::Number).map(|p| (p.text(), p.level)).collect();
        assert_eq!(numbered, vec![("first".to_string(), 0), ("nested".to_string(), 1), ("second".to_string(), 0)]);
        let image = doc.paras.iter().find_map(|p| p.image.as_ref()).expect("embedded picture");
        assert_eq!(image.ext, "png");
        assert!((image.frac * doc.looks.page.text_width() - 144.0).abs() < 1.0, "frac {}", image.frac);
        // And it writes back out as a package that reads the same.
        let back = read(&write(&doc), false).unwrap();
        assert_eq!(shape(&doc), shape(&back));
    }
}
