//! Packages: a zip, or a flat .fodp read as the package it stands for.

use super::*;

/// The entries of a package, as the Kotlin `readZip`: a flat OpenDocument file is read as the package it
/// stands for, and zip entries are read with the shared bounds.
pub fn entries_of(data: &[u8]) -> Result<Entries, String> {
    let xml_head = data.first() == Some(&b'<') || (data.len() >= 4 && data[0] == 0xEF && data[3] == b'<');
    if xml_head {
        if crate::office_logic::flat_odf_kind(data).is_some() {
            return flat_to_package(data);
        }
        return Err("Not a document package".into());
    }
    read_entries(data)
}

/// Base64 as Java's MIME decoder reads it (anything outside the alphabet is skipped), or None when damaged.
pub(super) fn base64_mime(s: &str) -> Option<Vec<u8>> {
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

/// Removes ` name="…"` (either quote) from a tag's attribute text (FlatOdf's attribute strips).
pub(super) fn strip_attr(attrs: &str, name: &str) -> String {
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

/// Flat OpenDocument to the entries a zipped package would have (`FlatOdf.toPackage`, manifest included, so
/// the editor can save it back as a package): embedded pictures become package files the readers find through
/// xlink:href, embedded objects (charts) become their own folders, and the one office:document is split into
/// content.xml / styles.xml / meta.xml / settings.xml.
pub(super) fn flat_to_package(data: &[u8]) -> Result<Entries, String> {
    let kind = crate::office_logic::flat_odf_kind(data).ok_or("Not an OpenDocument file")?;
    let mime = format!(
        "application/vnd.oasis.opendocument.{}",
        match kind {
            "odt" => "text",
            "odp" => "presentation",
            _ => "spreadsheet",
        }
    );
    let mut out: Entries = vec![("mimetype".into(), mime.clone().into_bytes())];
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
                set_entry(&mut out, &path, bytes);
                xml.push_str(&format!("<draw:image{} xlink:href=\"{path}\">", strip_attr(attrs, "xlink:href")));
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
        let attrs = strip_attr(&xml[o + "<draw:object".len()..tag_end], "xlink:href");
        body.push_str(&xml[pos..o]);
        body.push_str(&format!("<draw:object{attrs} xlink:href=\"./{name}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\">"));
        pos = xml[doc_end..].find("</draw:object>").map_or(doc_end, |k| doc_end + k);
    }
    body.push_str(&xml[pos..]);
    split_flat(&body, "", &mut out)?;
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";
    let mut manifest = format!(
        "{head}<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.3\">\
         <manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"{mime}\"/>"
    );
    for (name, _) in &out {
        if name.starts_with("Object ") && name.ends_with("/content.xml") {
            manifest.push_str(&format!(
                "<manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"application/vnd.oasis.opendocument.chart\"/>",
                esc(name.strip_suffix("content.xml").unwrap_or(name))
            ));
        }
    }
    for (name, _) in &out {
        if name == "mimetype" {
            continue;
        }
        let mt = if name.ends_with(".xml") {
            "text/xml".to_string()
        } else {
            format!("image/{}", name.rsplit('.').next().unwrap_or("").replace("jpg", "jpeg"))
        };
        manifest.push_str(&format!("<manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"{}\"/>", esc(name), esc(&mt)));
    }
    manifest.push_str("</manifest:manifest>");
    set_entry(&mut out, "META-INF/manifest.xml", manifest.into_bytes());
    Ok(out)
}

/// Index just past the </office:document> that closes the one opening at `start`, counting nested documents.
pub(super) fn matching_document_end(xml: &str, start: usize) -> Option<usize> {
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

/// Writes `xml` (one office:document) as content.xml, styles.xml, meta.xml and settings.xml under `prefix`.
pub(super) fn split_flat(xml: &str, prefix: &str, out: &mut Entries) -> Result<(), String> {
    let mut search = 0usize;
    let attrs = loop {
        let at = xml[search..].find("<office:document").map(|k| search + k).ok_or("Not an OpenDocument file")?;
        let after = at + "<office:document".len();
        if xml[after..].chars().next().map_or(false, |c| !(c.is_alphanumeric() || c == '_')) {
            let gt = xml[after..].find('>').map(|k| after + k).ok_or("Not an OpenDocument file")?;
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
            None => String::new(),
        }
    };
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";
    let fonts = part("font-face-decls");
    let auto = part("automatic-styles");
    set_entry(
        out,
        &format!("{prefix}content.xml"),
        format!("{head}<office:document-content{attrs}>{}{fonts}{auto}{}</office:document-content>", part("scripts"), part("body")).into_bytes(),
    );
    set_entry(
        out,
        &format!("{prefix}styles.xml"),
        format!("{head}<office:document-styles{attrs}>{fonts}{}{auto}{}</office:document-styles>", part("styles"), part("master-styles")).into_bytes(),
    );
    let meta = part("meta");
    if !meta.is_empty() {
        set_entry(out, &format!("{prefix}meta.xml"), format!("{head}<office:document-meta{attrs}>{meta}</office:document-meta>").into_bytes());
    }
    let settings = part("settings");
    if !settings.is_empty() {
        set_entry(
            out,
            &format!("{prefix}settings.xml"),
            format!("{head}<office:document-settings{attrs}>{settings}</office:document-settings>").into_bytes(),
        );
    }
    Ok(())
}
