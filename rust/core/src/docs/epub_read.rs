//! EPUB reader: an EPUB 2 or 3 book as one document. The chapters are read in their spine order through the HTML
//! reader ([`super::html::from_html`]); pictures in the book become data URLs, so they show in the document.
//! A book with DRM (encrypted chapters) gives a clear error; a damaged zip is salvaged as far as it goes.

use super::html::{base64_encode, from_html};
use super::model::*;
use crate::xml::{parse_lenient, Node};
use std::collections::HashMap;
use std::io::Read;

/// Largest unpacked size of one part, and of the whole book (a zip bomb stops here).
const MAX_PART: u64 = 64 << 20;
const MAX_TOTAL: u64 = 400 << 20;
/// Most chapters read; a longer spine is cut there.
const MAX_CHAPTERS: usize = 5_000;

/// The parts of a book by their path in the zip.
struct Parts {
    files: HashMap<String, Vec<u8>>,
}

impl Parts {
    fn open(bytes: &[u8]) -> Result<Parts, String> {
        let mut files = HashMap::new();
        let mut total = 0u64;
        match zip::ZipArchive::new(std::io::Cursor::new(bytes)) {
            Ok(mut z) => {
                for i in 0..z.len() {
                    let Ok(mut f) = z.by_index(i) else { continue };
                    if f.is_dir() {
                        continue;
                    }
                    let Ok(name) = f.name().map(|n| n.to_string()) else { continue };
                    let mut data = Vec::new();
                    if (&mut f).take(MAX_PART + 1).read_to_end(&mut data).is_err() || data.len() as u64 > MAX_PART {
                        continue;
                    }
                    total += data.len() as u64;
                    if total > MAX_TOTAL {
                        return Err("This book is too large to open".into());
                    }
                    files.insert(name, data);
                }
            }
            Err(_) => {
                for (name, data) in crate::zip_salvage::salvage(bytes) {
                    files.insert(name, data);
                }
            }
        }
        if files.is_empty() {
            return Err("This book is damaged".into());
        }
        Ok(Parts { files })
    }

    fn get(&self, path: &str) -> Option<&Vec<u8>> {
        self.files.get(path).or_else(|| {
            // Some books differ in letter case between the manifest and the zip.
            let low = path.to_lowercase();
            self.files.iter().find(|(k, _)| k.to_lowercase() == low).map(|(_, v)| v)
        })
    }
}

/// `dir/../a%20b.xhtml#x` relative to `base_dir` -> the zip path `a b.xhtml`.
fn resolve(base_dir: &str, href: &str) -> String {
    let href = href.split(['#', '?']).next().unwrap_or("");
    let href = percent_decode(href);
    let mut parts: Vec<&str> = if href.starts_with('/') { Vec::new() } else { base_dir.split('/').filter(|s| !s.is_empty()).collect() };
    for seg in href.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn dir_of(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

fn mime_of(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        _ => "image/jpeg",
    }
}

/// The chapter's markup with each picture's `src` as a data URL, so the HTML reader, which never reads other files,
/// can show it.
fn inline_pictures(html: &str, chapter_dir: &str, parts: &Parts, budget: &mut u64) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut at = 0;
    let mut search = 0;
    while let Some(rel) = lower[search..].find('<') {
        let tag_start = search + rel;
        let name_end = lower[tag_start + 1..].find(|c: char| !c.is_ascii_alphanumeric()).map_or(lower.len(), |k| tag_start + 1 + k);
        let name = &lower[tag_start + 1..name_end];
        let Some(tag_end) = lower[tag_start..].find('>').map(|k| tag_start + k) else { break };
        search = tag_end + 1;
        if name != "img" && name != "image" {
            continue;
        }
        for attr in ["src="] {
            let Some(a) = lower[tag_start..tag_end].find(attr).map(|k| tag_start + k + attr.len()) else { continue };
            let quote = html.as_bytes().get(a).copied();
            let (v_start, v_end) = match quote {
                Some(q @ (b'"' | b'\'')) => match html[a + 1..tag_end].find(q as char) {
                    Some(k) => (a + 1, a + 1 + k),
                    None => continue,
                },
                _ => (a, html[a..tag_end].find(|c: char| c.is_whitespace() || c == '/').map_or(tag_end, |k| a + k)),
            };
            let value = &html[v_start..v_end];
            if value.starts_with("data:") || value.contains("://") {
                break;
            }
            let path = resolve(chapter_dir, value);
            if let Some(bytes) = parts.get(&path) {
                if (bytes.len() as u64) <= *budget {
                    *budget -= bytes.len() as u64;
                    out.push_str(&html[at..v_start]);
                    out.push_str(&format!("data:{};base64,{}", mime_of(&path), base64_encode(bytes)));
                    at = v_end;
                }
            }
            break;
        }
    }
    out.push_str(&html[at..]);
    out
}

/// Reads an EPUB book. Errors are plain sentences for the user.
pub fn read_epub(bytes: &[u8]) -> Result<Document, String> {
    let parts = Parts::open(bytes)?;
    // DRM: chapters listed as encrypted (font obfuscation alone, which only hides fonts, is not DRM).
    if let Some(enc) = parts.get("META-INF/encryption.xml").and_then(|b| parse_lenient(b).ok()) {
        let locked = enc.all_local("EncryptedData").iter().any(|d| {
            let algo = d.all_local("EncryptionMethod").first().and_then(|m| m.attr("Algorithm")).unwrap_or("");
            let font = algo.contains("obfuscation") || algo.contains("idpf.org/2008/embedding");
            let uri = d.all_local("CipherReference").first().and_then(|c| c.attr("URI")).unwrap_or("").to_ascii_lowercase();
            !font && !(uri.ends_with(".otf") || uri.ends_with(".ttf") || uri.ends_with(".woff") || uri.ends_with(".woff2"))
        });
        if locked || parts.get("META-INF/rights.xml").is_some() {
            return Err("This book is protected with DRM, so Voffice can’t open it".into());
        }
    }
    // The package file: named in META-INF/container.xml, else the first .opf in the zip.
    let opf_path = parts
        .get("META-INF/container.xml")
        .and_then(|b| parse_lenient(b).ok())
        .and_then(|c| c.all_local("rootfile").iter().find_map(|r| r.attr("full-path").map(str::to_string)))
        .filter(|p| parts.get(p).is_some())
        .or_else(|| {
            let mut opfs: Vec<&String> = parts.files.keys().filter(|k| k.to_ascii_lowercase().ends_with(".opf")).collect();
            opfs.sort();
            opfs.first().map(|s| s.to_string())
        });
    let opf: Option<Node> = opf_path.as_ref().and_then(|p| parts.get(p)).and_then(|b| parse_lenient(b).ok());
    let base = opf_path.as_deref().map(dir_of).unwrap_or("").to_string();
    let mut chapters: Vec<String> = Vec::new();
    let mut title = String::new();
    let mut language = String::new();
    let mut author = String::new();
    if let Some(opf) = &opf {
        let manifest: HashMap<&str, (&str, &str)> = opf
            .all_local("item")
            .iter()
            .filter_map(|i| Some((i.attr("id")?, (i.attr("href")?, i.attr("media-type").unwrap_or("")))))
            .collect();
        for r in opf.all_local("itemref") {
            if let Some((href, media)) = r.attr("idref").and_then(|id| manifest.get(id)) {
                if media.contains("html") || media.is_empty() {
                    chapters.push(resolve(&base, href));
                }
            }
        }
        title = opf.all_local("title").first().map(|t| t.text.trim().to_string()).unwrap_or_default();
        language = opf.all_local("language").first().map(|t| t.text.trim().to_string()).unwrap_or_default();
        author = opf.all_local("creator").first().map(|t| t.text.trim().to_string()).unwrap_or_default();
    }
    // No spine (a damaged package): every HTML part, in name order.
    if chapters.is_empty() {
        let mut all: Vec<String> = parts
            .files
            .keys()
            .filter(|k| {
                let l = k.to_ascii_lowercase();
                (l.ends_with(".xhtml") || l.ends_with(".html") || l.ends_with(".htm")) && !l.starts_with("meta-inf/")
            })
            .cloned()
            .collect();
        all.sort();
        chapters = all;
    }
    if chapters.is_empty() {
        return Err("This book has no chapters that Voffice can read".into());
    }
    let mut doc = Document::default();
    let mut budget = MAX_TOTAL;
    let mut seen = std::collections::HashSet::new();
    for path in chapters.iter().take(MAX_CHAPTERS) {
        if !seen.insert(path.clone()) {
            continue;
        }
        let Some(raw) = parts.get(path) else { continue };
        let html = crate::office_logic::decode_html(raw);
        let html = inline_pictures(&html, dir_of(path), &parts, &mut budget);
        let mut ch = from_html(&html);
        doc.blocks.append(&mut ch.blocks);
        doc.footnotes.append(&mut ch.footnotes);
        doc.endnotes.append(&mut ch.endnotes);
    }
    if doc.blocks.is_empty() {
        return Err("This book has no text that Voffice can read".into());
    }
    doc.title = title;
    doc.language = language;
    doc.author = author;
    Ok(doc)
}
