//! EPUB 3 books (with an EPUB 2 table of contents for older readers), and PDF text turned into reflowing paragraphs.

use std::io::{Cursor, Write};

/// One chapter: a title and its paragraphs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chapter {
    pub title: String,
    pub paragraphs: Vec<String>,
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            // Characters XML 1.0 does not allow.
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            '\u{FFFE}' | '\u{FFFF}' => {}
            c => o.push(c),
        }
    }
    o
}

/// Writes an EPUB file. `lang` is a BCP 47 tag such as "en"; `id` should be unique to the book (a UUID or a hash of the source).
pub fn write(title: &str, author: &str, lang: &str, id: &str, chapters: &[Chapter]) -> Result<Vec<u8>, String> {
    let err = |e: zip::result::ZipError| e.to_string();
    let io = |e: std::io::Error| e.to_string();
    let title = if title.trim().is_empty() { "Untitled" } else { title.trim() };
    let lang = if lang.trim().is_empty() { "en" } else { lang.trim() };
    let chapters: Vec<Chapter> = if chapters.is_empty() { vec![Chapter { title: title.into(), paragraphs: vec![] }] } else { chapters.to_vec() };
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    // The mimetype entry comes first and is stored uncompressed, so readers can recognise the file.
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflated = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    z.start_file("mimetype", stored).map_err(err)?;
    z.write_all(b"application/epub+zip").map_err(io)?;
    z.start_file("META-INF/container.xml", deflated).map_err(err)?;
    z.write_all(br#"<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#).map_err(io)?;
    let (t, a, l) = (esc(title), esc(author), esc(lang));
    let mut manifest = String::new();
    let mut spine = String::new();
    let mut nav = String::new();
    let mut ncx = String::new();
    for (i, ch) in chapters.iter().enumerate() {
        let name = format!("c{:04}.xhtml", i + 1);
        let ct = esc(if ch.title.trim().is_empty() { title } else { ch.title.trim() });
        let mut body = format!("<h2>{ct}</h2>\n");
        for p in &ch.paragraphs {
            if !p.trim().is_empty() {
                body.push_str(&format!("<p>{}</p>\n", esc(p.trim())));
            }
        }
        z.start_file(format!("OEBPS/{name}"), deflated).map_err(err)?;
        write!(z, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xml:lang=\"{l}\" lang=\"{l}\"><head><title>{ct}</title><link rel=\"stylesheet\" href=\"style.css\"/></head><body>\n{body}</body></html>").map_err(io)?;
        manifest.push_str(&format!("<item id=\"c{i}\" href=\"{name}\" media-type=\"application/xhtml+xml\"/>"));
        spine.push_str(&format!("<itemref idref=\"c{i}\"/>"));
        nav.push_str(&format!("<li><a href=\"{name}\">{ct}</a></li>"));
        ncx.push_str(&format!("<navPoint id=\"n{i}\" playOrder=\"{}\"><navLabel><text>{ct}</text></navLabel><content src=\"{name}\"/></navPoint>", i + 1));
    }
    z.start_file("OEBPS/style.css", deflated).map_err(err)?;
    z.write_all(b"body{line-height:1.5;margin:0 4%}h2{margin:1.2em 0 .6em}p{margin:0 0 .8em;text-indent:0}").map_err(io)?;
    z.start_file("OEBPS/nav.xhtml", deflated).map_err(err)?;
    write!(z, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" lang=\"{l}\"><head><title>{t}</title></head><body><nav epub:type=\"toc\" id=\"toc\"><h1>{t}</h1><ol>{nav}</ol></nav></body></html>").map_err(io)?;
    let uid = esc(if id.is_empty() { "urn:voffice:book" } else { id });
    z.start_file("OEBPS/toc.ncx", deflated).map_err(err)?;
    write!(z, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<ncx xmlns=\"http://www.daisy.org/z3986/2005/ncx/\" version=\"2005-1\"><head><meta name=\"dtb:uid\" content=\"{uid}\"/></head><docTitle><text>{t}</text></docTitle><navMap>{ncx}</navMap></ncx>").map_err(io)?;
    let modified = crate::pdf_edit::pdf_date();
    // D:YYYYMMDDHHmmSSZ -> YYYY-MM-DDTHH:mm:SSZ
    let m = modified.trim_start_matches("D:");
    let modified = if m.len() >= 14 { format!("{}-{}-{}T{}:{}:{}Z", &m[0..4], &m[4..6], &m[6..8], &m[8..10], &m[10..12], &m[12..14]) } else { "2026-01-01T00:00:00Z".into() };
    z.start_file("OEBPS/content.opf", deflated).map_err(err)?;
    write!(z, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"uid\" xml:lang=\"{l}\"><metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:identifier id=\"uid\">{uid}</dc:identifier><dc:title>{t}</dc:title><dc:language>{l}</dc:language>{}<meta property=\"dcterms:modified\">{modified}</meta></metadata><manifest><item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/><item id=\"ncx\" href=\"toc.ncx\" media-type=\"application/x-dtbncx+xml\"/><item id=\"css\" href=\"style.css\" media-type=\"text/css\"/>{manifest}</manifest><spine toc=\"ncx\">{spine}</spine></package>",
        if a.is_empty() { String::new() } else { format!("<dc:creator>{a}</dc:creator>") }).map_err(io)?;
    Ok(z.finish().map_err(err)?.into_inner())
}

/// The text of a PDF page as paragraphs: lines of one paragraph are joined, a word broken with a hyphen at a line end is put
/// back together, and a paragraph ends at a blank line, before a bullet or a number, or after a short line that ends a sentence.
pub fn paragraphs(page_text: &str) -> Vec<String> {
    let lines: Vec<&str> = page_text.lines().map(str::trim).collect();
    let full = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
    let mut out = Vec::new();
    let mut cur = String::new();
    let flush = |cur: &mut String, out: &mut Vec<String>| {
        if !cur.trim().is_empty() {
            out.push(cur.trim().to_string());
        }
        cur.clear();
    };
    let starts_item = |l: &str| {
        let mut c = l.chars();
        match c.next() {
            Some('•' | '‣' | '▪' | '–' | '-' | '*') => true,
            Some(d) if d.is_ascii_digit() => {
                let rest: String = l.chars().skip(1).take(3).collect();
                let rest = rest.trim_start_matches(|c: char| c.is_ascii_digit());
                (rest.starts_with(". ") || rest.starts_with(") ")) && l.chars().take_while(|c| c.is_ascii_digit()).count() <= 2
            }
            _ => false,
        }
    };
    for (i, line) in lines.iter().enumerate() {
        if line.is_empty() {
            flush(&mut cur, &mut out);
            continue;
        }
        let first_lower = line.chars().next().is_some_and(char::is_lowercase);
        if cur.is_empty() {
            cur.push_str(line);
        } else if cur.ends_with('-') && cur.chars().rev().nth(1).is_some_and(char::is_alphabetic) && first_lower {
            cur.pop();
            cur.push_str(line);
        } else {
            cur.push(' ');
            cur.push_str(line);
        }
        let next = lines.get(i + 1).copied().unwrap_or("");
        let ends = line.chars().last().is_some_and(|c| ".!?:”\"".contains(c));
        if ends && (line.chars().count() as f32) < full as f32 * 0.7 && !next.chars().next().is_some_and(char::is_lowercase) {
            flush(&mut cur, &mut out);
        } else if !next.is_empty() && starts_item(next) {
            flush(&mut cur, &mut out);
        }
    }
    flush(&mut cur, &mut out);
    out
}

/// A PDF's text layer as an EPUB book. Chapters follow the top level of the PDF's outline when it has one (each chapter runs from
/// its page to the next chapter's page), else every 10 pages make a chapter. A paragraph cut by a page end is joined again.
pub fn from_pdf(bytes: &[u8], title: &str, author: &str, lang: &str) -> Result<Vec<u8>, String> {
    let pages: Vec<String> = crate::pdf_text::pages_text(bytes)?.iter().map(|p| p.text()).collect();
    if pages.iter().all(|p| p.trim().is_empty()) {
        return Err("This PDF has no text layer".into());
    }
    let outline: Vec<(String, usize)> = crate::pdf::outline(bytes)
        .unwrap_or_default()
        .into_iter()
        .filter(|e| e.level == 0 && e.page >= 0 && (e.page as usize) < pages.len())
        .map(|e| (e.title, e.page as usize))
        .collect();
    let mut starts: Vec<(String, usize)> = Vec::new();
    for (t, p) in outline {
        if starts.last().map_or(true, |(_, q)| p > *q) {
            starts.push((t, p));
        }
    }
    if starts.is_empty() {
        starts = (0..pages.len()).step_by(10).map(|p| (format!("Pages {}–{}", p + 1, (p + 10).min(pages.len())), p)).collect();
    } else if starts[0].1 > 0 {
        starts.insert(0, (title.to_string(), 0));
    }
    let mut chapters = Vec::new();
    for (i, (t, from)) in starts.iter().enumerate() {
        let to = starts.get(i + 1).map_or(pages.len(), |s| s.1);
        let mut paras: Vec<String> = Vec::new();
        for page in &pages[*from..to] {
            let mut ps = paragraphs(page);
            // Join a paragraph that runs on from the last page (it ended without a full stop and this one starts in lower case).
            if let (Some(last), Some(first)) = (paras.last_mut(), ps.first()) {
                if !last.ends_with(|c: char| ".!?:”\"".contains(c)) && first.chars().next().is_some_and(char::is_lowercase) {
                    if last.ends_with('-') {
                        last.pop();
                    } else {
                        last.push(' ');
                    }
                    last.push_str(first);
                    ps.remove(0);
                }
            }
            paras.extend(ps);
        }
        chapters.push(Chapter { title: t.clone(), paragraphs: paras });
    }
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes.iter().step_by((bytes.len() / 65536).max(1)) {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    write(title, author, lang, &format!("urn:voffice:{h:016x}"), &chapters)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs_join_lines_and_hyphens() {
        let t = "The quick brown fox jumps over the lazy\ndog and runs into the exam-\nple forest without a stop.\nShort end.\n\n• one bullet\n1. a number\nNext para";
        let p = paragraphs(t);
        assert_eq!(p, ["The quick brown fox jumps over the lazy dog and runs into the example forest without a stop.", "Short end.", "• one bullet", "1. a number Next para"]);
    }

    #[test]
    fn epub_has_the_parts_readers_need() {
        let b = write("A & B", "Me", "en", "urn:x", &[Chapter { title: "One <1>".into(), paragraphs: vec!["Hello \u{1} world".into()] }]).unwrap();
        assert_eq!(&b[30..38], b"mimetype");
        let mut z = zip::ZipArchive::new(Cursor::new(b)).unwrap();
        assert_eq!(z.by_index(0).unwrap().compression(), zip::CompressionMethod::Stored);
        let mut s = String::new();
        std::io::Read::read_to_string(&mut z.by_name("OEBPS/c0001.xhtml").unwrap(), &mut s).unwrap();
        assert!(s.contains("<h2>One &lt;1&gt;</h2>") && s.contains("<p>Hello  world</p>"), "{s}");
        let mut opf = String::new();
        std::io::Read::read_to_string(&mut z.by_name("OEBPS/content.opf").unwrap(), &mut opf).unwrap();
        assert!(opf.contains("<dc:title>A &amp; B</dc:title>") && opf.contains("properties=\"nav\""));
    }
}
