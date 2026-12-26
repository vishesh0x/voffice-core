//! Files of OpenOffice 1 and StarOffice 6 and 7 (.sxw, .sxc, .sxi, .sxd and their templates). Their XML is the one that
//! OpenDocument came from. This module changes it to OpenDocument in memory, and the usual readers do the rest.

use crate::slides::model::Entries;
use crate::xml::{Item, Node};
use std::io::{Cursor, Write};

const NAMES: [(&str, &str, &str); 15] = [
    ("http://openoffice.org/2000/office", "office", "urn:oasis:names:tc:opendocument:xmlns:office:1.0"),
    ("http://openoffice.org/2000/style", "style", "urn:oasis:names:tc:opendocument:xmlns:style:1.0"),
    ("http://openoffice.org/2000/text", "text", "urn:oasis:names:tc:opendocument:xmlns:text:1.0"),
    ("http://openoffice.org/2000/table", "table", "urn:oasis:names:tc:opendocument:xmlns:table:1.0"),
    ("http://openoffice.org/2000/drawing", "draw", "urn:oasis:names:tc:opendocument:xmlns:drawing:1.0"),
    ("http://openoffice.org/2000/datastyle", "number", "urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0"),
    ("http://openoffice.org/2000/chart", "chart", "urn:oasis:names:tc:opendocument:xmlns:chart:1.0"),
    ("http://openoffice.org/2000/dr3d", "dr3d", "urn:oasis:names:tc:opendocument:xmlns:dr3d:1.0"),
    ("http://openoffice.org/2000/form", "form", "urn:oasis:names:tc:opendocument:xmlns:form:1.0"),
    ("http://openoffice.org/2000/script", "script", "urn:oasis:names:tc:opendocument:xmlns:script:1.0"),
    ("http://openoffice.org/2000/presentation", "presentation", "urn:oasis:names:tc:opendocument:xmlns:presentation:1.0"),
    ("http://openoffice.org/2000/meta", "meta", "urn:oasis:names:tc:opendocument:xmlns:meta:1.0"),
    ("http://openoffice.org/2001/config", "config", "urn:oasis:names:tc:opendocument:xmlns:config:1.0"),
    ("http://www.w3.org/1999/XSL/Format", "fo", "urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"),
    ("http://www.w3.org/2000/svg", "svg", "urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"),
];

const OLD: &str = "application/vnd.sun.xml.";

/// The type of an OpenDocument file for one of the older kind.
fn new_type(t: &str) -> Option<String> {
    let t = t.trim().strip_prefix(OLD)?;
    let (kind, more) = t.split_once('.').map_or((t, ""), |(k, m)| (k, m));
    let kind = match kind {
        "writer" if more == "global" => "text-master",
        "writer" => "text",
        "calc" => "spreadsheet",
        "impress" => "presentation",
        "draw" => "graphics",
        "math" => "formula",
        "chart" => "chart",
        _ => return None,
    };
    Some(format!("application/vnd.oasis.opendocument.{kind}{}", if more == "template" { "-template" } else { "" }))
}

/// The OpenDocument package of an older file. None: it is no such file.
pub(crate) fn to_opendocument(bytes: &[u8]) -> Option<Vec<u8>> {
    // The type stands near the start, as text that is not packed; some writers leave it out.
    let near = |w: &str| bytes[..bytes.len().min(2_000_000)].windows(w.len()).any(|b| b == w.as_bytes());
    if !bytes.starts_with(b"PK") {
        return None;
    }
    let named = near(OLD);
    if !named && near("vnd.oasis.opendocument") {
        return None;
    }
    if !named && !(zip::ZipArchive::new(Cursor::new(bytes)).is_ok_and(|z| z.index_for_name("content.xml").is_some())) {
        return None;
    }
    let mut parts: Entries = crate::slides::model::read_entries(bytes).ok()?;
    let content = &parts.iter().find(|p| p.0 == "content.xml")?.1;
    if !content.windows(33).take(4_000).any(|w| w == NAMES[0].0.as_bytes()) {
        return None;
    }
    let mut mime = None;
    for (name, data) in &mut parts {
        let file = name.rsplit('/').next().unwrap_or("");
        if name == "mimetype" {
            mime = new_type(&String::from_utf8_lossy(data));
        } else if name == "META-INF/manifest.xml" {
            let mut t = String::from_utf8_lossy(data).replace("http://openoffice.org/2001/manifest", "urn:oasis:names:tc:opendocument:xmlns:manifest:1.0");
            for part in t.clone().split('"').filter(|p| p.starts_with(OLD)) {
                t = t.replace(&format!("\"{part}\""), &format!("\"{}\"", new_type(part).unwrap_or_default()));
            }
            *data = t.into_bytes();
        } else if matches!(file, "content.xml" | "styles.xml" | "meta.xml" | "settings.xml") {
            if let Some(x) = part(data) {
                *data = x;
            }
        }
    }
    let mime = mime.unwrap_or_else(|| "application/vnd.oasis.opendocument.text".into());
    parts.retain(|p| p.0 != "mimetype" && !p.0.ends_with('/'));
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    z.start_file("mimetype", o.compression_method(zip::CompressionMethod::Stored)).ok()?;
    z.write_all(mime.as_bytes()).ok()?;
    for (n, b) in &parts {
        z.start_file(n.as_str(), o.compression_method(zip::CompressionMethod::Deflated)).ok()?;
        z.write_all(b).ok()?;
    }
    Some(z.finish().ok()?.into_inner())
}

/// One XML part as OpenDocument.
fn part(data: &[u8]) -> Option<Vec<u8>> {
    let mut root = crate::xml::parse_lenient(data).ok()?;
    if !root.attrs.iter().any(|a| NAMES.iter().any(|n| n.0 == a.1)) {
        return None;
    }
    crate::xml::canon_prefixes(&mut root, &NAMES.map(|n| (n.0, n.1)));
    for (k, v) in &mut root.attrs {
        if k.starts_with("xmlns:") {
            if let Some(n) = NAMES.iter().find(|n| n.0 == v) {
                *v = n.2.into();
            }
        }
    }
    // The new names can need a space that the part did not have.
    for (p, uri) in NAMES.iter().map(|n| (n.1, n.2)).filter(|n| matches!(n.0, "office" | "svg" | "text" | "draw" | "fo" | "style")).chain([("dc", "http://purl.org/dc/elements/1.1/")]) {
        let k = format!("xmlns:{p}");
        if root.attr(&k).is_none() {
            root.set_attr(&k, Some(uri));
        }
    }
    let class = root.attr("office:class").map(str::to_string);
    root.set_attr("office:class", None);
    root.set_attr("office:version", Some("1.2"));
    change(&mut root, "", 0);
    if let Some(class) = class {
        if let Some(b) = root.child_mut("office:body") {
            let inside = Node { name: format!("office:{class}"), children: std::mem::take(&mut b.children), order: std::mem::take(&mut b.order), ..Default::default() };
            b.children.push(inside);
            b.order = vec![Item::Child(0)];
        }
    }
    let mut x = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    root.to_mixed_xml(&mut x);
    Some(x.into_bytes())
}

fn renamed(n: &mut Node, name: &str) {
    n.name = name.into();
}

fn moved(n: &mut Node, from: &str, to: &str) {
    if let Some(a) = n.attrs.iter_mut().find(|a| a.0 == from) {
        a.0 = to.into();
    }
}

/// Changes an element and all in it. `family`: the family of the style that it stands in.
fn change(n: &mut Node, family: &str, depth: usize) {
    if depth > 400 {
        return;
    }
    let mut family = family.to_string();
    match n.name.as_str() {
        "office:font-decls" => renamed(n, "office:font-face-decls"),
        "style:font-decl" => {
            renamed(n, "style:font-face");
            moved(n, "fo:font-family", "svg:font-family");
        }
        "style:style" | "style:default-style" => {
            if n.attr("style:family") == Some("graphics") {
                n.set_attr("style:family", Some("graphic"));
            }
            family = n.attr("style:family").unwrap_or("").to_string();
        }
        "style:page-master" => {
            renamed(n, "style:page-layout");
            family = "page".into();
        }
        "style:header-style" | "style:footer-style" => family = "header".into(),
        "text:list-level-style-bullet" | "text:list-level-style-number" | "text:list-level-style-image" | "text:outline-level-style" => family = "list".into(),
        "text:ordered-list" | "text:unordered-list" => renamed(n, "text:list"),
        "text:h" => moved(n, "text:level", "text:outline-level"),
        "text:tab-stop" => renamed(n, "text:tab"),
        "table:sub-table" => {
            renamed(n, "table:table");
            n.set_attr("table:is-sub-table", Some("true"));
        }
        "text:footnote" | "text:endnote" => {
            let class = n.name.trim_start_matches("text:").to_string();
            renamed(n, "text:note");
            n.set_attr("text:note-class", Some(&class));
        }
        "text:footnote-citation" | "text:endnote-citation" => renamed(n, "text:note-citation"),
        "text:footnote-body" | "text:endnote-body" => renamed(n, "text:note-body"),
        "text:footnotes-configuration" | "text:endnotes-configuration" => {
            let class = if n.name.contains("foot") { "footnote" } else { "endnote" };
            renamed(n, "text:notes-configuration");
            n.set_attr("text:note-class", Some(class));
        }
        "chart:chart" | "chart:series" => {
            if let Some(c) = n.attr("chart:class").filter(|c| !c.contains(':')).map(|c| format!("chart:{c}")) {
                n.set_attr("chart:class", Some(&c));
            }
        }
        "office:annotation" | "office:change-info" => {
            for (keys, el) in [(["office:create-date", "office:chg-date-time"], "dc:date"), (["office:author", "office:chg-author"], "dc:creator")] {
                for k in keys {
                    if let Some(v) = n.attr(k).map(str::to_string) {
                        n.set_attr(k, None);
                        n.insert(0, Node { name: el.into(), text: v.clone(), order: vec![Item::Text(v)], ..Default::default() });
                    }
                }
            }
        }
        _ => {}
    }
    values(n);
    // The text of old files does not say which formulas it has.
    if let Some(f) = n.attr("table:formula").filter(|f| f.starts_with('=')).map(|f| format!("oooc:{f}")) {
        n.set_attr("table:formula", Some(&f));
    }
    for i in 0..n.children.len() {
        change(&mut n.children[i], &family, depth + 1);
    }
    if n.children.iter().any(|c| c.name == "style:properties") {
        properties(n, &family);
    }
    if n.children.iter().any(|c| is_framed(c)) && n.name != "draw:frame" {
        n.children.iter_mut().filter(|c| is_framed(c)).for_each(framed);
    }
}

/// Values that have another name or form now.
fn values(n: &mut Node) {
    let cell = n.name.starts_with("table:") || n.name.starts_with("text:");
    for (k, v) in &mut n.attrs {
        if cell {
            if let Some(last) = k.strip_prefix("table:").or(k.strip_prefix("text:")).filter(|l| matches!(*l, "value-type" | "value" | "date-value" | "time-value" | "boolean-value" | "string-value" | "currency")) {
                *k = format!("office:{last}");
            }
        }
        match k.as_str() {
            "xlink:href" => {
                if let Some(p) = v.strip_prefix('#').filter(|p| p.starts_with("Pictures/") || p.starts_with("./") || p.starts_with("Object")) {
                    *v = p.to_string();
                }
            }
            "style:page-master-name" => *k = "style:page-layout-name".into(),
            _ => {}
        }
        // Lengths in "inch"; several can stand in one value.
        if v.contains("inch") && !matches!(k.as_str(), "office:string-value" | "table:formula" | "text:formula" | "xlink:href") && !k.ends_with("name") {
            let mut out = String::with_capacity(v.len());
            let mut rest = v.as_str();
            while let Some(i) = rest.find("inch") {
                let digit = rest[..i].chars().next_back().is_some_and(|c| c.is_ascii_digit());
                out += &rest[..i];
                out += if digit { "in" } else { "inch" };
                rest = &rest[i + 4..];
            }
            *v = out + rest;
        }
    }
}

fn is_framed(n: &Node) -> bool {
    matches!(n.name.as_str(), "draw:text-box" | "draw:image" | "draw:object" | "draw:object-ole" | "draw:plugin" | "draw:applet" | "draw:floating-frame")
}

/// Puts a frame around a text box, a picture or an object: the place and the look are those of the frame now.
fn framed(n: &mut Node) {
    let mut inside = std::mem::take(n);
    let own = |k: &str| k.starts_with("xlink:") || matches!(k, "fo:min-height" | "fo:min-width" | "draw:chain-next-name" | "draw:filter-name" | "draw:class-id" | "draw:mime-type" | "draw:notify-on-update-of-ranges" | "table:notify-on-update-of-ranges" | "draw:code" | "draw:archive" | "draw:frame-name");
    let (keep, frame): (Vec<_>, Vec<_>) = std::mem::take(&mut inside.attrs).into_iter().partition(|a| own(&a.0));
    inside.attrs = keep;
    let mut out = Node { name: "draw:frame".into(), attrs: frame, ..Default::default() };
    let outer: Vec<Node> = inside.children.iter().filter(|c| matches!(c.name.as_str(), "svg:desc" | "svg:title" | "draw:contour-polygon" | "draw:contour-path" | "office:events")).cloned().collect();
    inside.retain_children(|c| !matches!(c.name.as_str(), "svg:desc" | "svg:title" | "draw:contour-polygon" | "draw:contour-path" | "office:events" | "draw:thumbnail"));
    out.add(inside);
    outer.into_iter().for_each(|c| out.add(c));
    *n = out;
}

/// Whether a property belongs to the letters.
fn of_text(k: &str) -> bool {
    let Some((space, l)) = k.split_once(':') else { return false };
    let l = l.trim_end_matches("-asian").trim_end_matches("-complex");
    match space {
        "fo" => matches!(l, "color" | "font-family" | "font-size" | "font-style" | "font-variant" | "font-weight" | "font-size-rel" | "letter-spacing" | "language" | "country" | "text-shadow" | "text-transform" | "score-spaces" | "hyphenate" | "hyphenation-remain-char-count" | "hyphenation-push-char-count"),
        "style" => {
            l.starts_with("font-") || l.starts_with("text-underline") || l.starts_with("text-line-through") || l.starts_with("text-combine") || l.starts_with("text-rotation")
                || matches!(l, "text-position" | "text-crossing-out" | "text-outline" | "text-blinking" | "text-background-color" | "text-emphasize" | "text-scale" | "text-relief" | "letter-kerning" | "use-window-font-color" | "language" | "country")
        }
        _ => false,
    }
}

/// Whether a property belongs to the paragraph.
fn of_paragraph(k: &str) -> bool {
    matches!(
        k,
        "fo:line-height" | "style:line-height-at-least" | "style:line-spacing" | "fo:text-align" | "fo:text-align-last" | "style:justify-single-word" | "style:break-inside" | "fo:widows" | "fo:orphans" | "fo:text-indent" | "style:auto-text-indent"
            | "fo:hyphenation-keep" | "fo:hyphenation-ladder-count" | "style:tab-stop-distance" | "text:number-lines" | "text:line-number" | "text:enable-numbering" | "style:text-autospace" | "style:punctuation-wrap" | "style:line-break" | "style:register-true" | "style:font-independent-line-spacing" | "fo:keep-with-next"
    )
}

/// The properties of one style, which now have an element for each kind of thing.
fn properties(style: &mut Node, family: &str) {
    let Some(at) = style.children.iter().position(|c| c.name == "style:properties") else { return };
    let old = style.children[at].clone();
    let main = match family {
        "text" => "style:text-properties",
        "paragraph" => "style:paragraph-properties",
        "table" => "style:table-properties",
        "table-column" => "style:table-column-properties",
        "table-row" => "style:table-row-properties",
        "table-cell" => "style:table-cell-properties",
        "section" => "style:section-properties",
        "ruby" => "style:ruby-properties",
        "drawing-page" => "style:drawing-page-properties",
        "chart" => "style:chart-properties",
        "page" => "style:page-layout-properties",
        "header" => "style:header-footer-properties",
        "list" => "style:list-level-properties",
        _ => "style:graphic-properties",
    };
    let (mut first, mut paragraph, mut text) = (Node::new(main, &[]), Node::new("style:paragraph-properties", &[]), Node::new("style:text-properties", &[]));
    for (k, v) in old.attrs {
        // The picture behind a cell and its colour are of the cell; the margins of a shape are of the shape.
        let whole = matches!(family, "text" | "paragraph" | "list") || !matches!(family, "page" | "header" | "table" | "table-column" | "table-row" | "section" | "ruby" | "drawing-page");
        if whole && of_text(&k) {
            letters(&mut text, &k, &v);
        } else if matches!(family, "table-cell" | "graphic" | "presentation" | "") && (of_paragraph(&k) || family == "table-cell" && k == "fo:margin-left") {
            line(&mut paragraph, &k, &v);
        } else if family == "chart" && matches!(k.split(':').next(), Some("draw" | "svg")) {
            // The lines and fills of a chart have an element of their own.
            graphic(first.child_or_add("style:graphic-properties"), &k, &v);
        } else if family == "paragraph" {
            line(&mut first, &k, &v);
        } else {
            graphic(&mut first, &k, &v);
        }
    }
    for c in old.children {
        let to = match c.name.as_str() {
            "style:tab-stops" | "style:drop-cap" if main != "style:paragraph-properties" => &mut paragraph,
            _ => &mut first,
        };
        let mut c = c;
        for t in c.children.iter_mut().filter(|t| t.name == "style:tab-stop") {
            moved(t, "style:leader-char", "style:leader-text");
            if t.attr("style:leader-text").is_some_and(|l| !l.trim().is_empty()) {
                t.set_attr("style:leader-style", Some("dotted"));
            }
        }
        to.add(c);
    }
    let mut new: Vec<Node> = Vec::new();
    // The part for lines and fills of a chart was held in the first one.
    if let Some(i) = first.children.iter().position(|c| c.name == "style:graphic-properties") {
        new.push(first.children[i].clone());
        first.retain_children(|c| c.name != "style:graphic-properties");
    }
    new.insert(0, first);
    new.extend([paragraph, text]);
    new.retain(|n| !n.attrs.is_empty() || !n.children.is_empty());
    let mut after = style.children.split_off(at);
    after.remove(0);
    style.children.extend(new);
    style.children.extend(after);
    style.text.clear();
    style.order = (0..style.children.len()).map(Item::Child).collect();
}

fn graphic(n: &mut Node, k: &str, v: &str) {
    match k {
        "draw:transparency" => {
            if let Some(t) = v.trim_end_matches('%').parse::<f32>().ok() {
                n.set_attr("draw:opacity", Some(&format!("{}%", 100.0 - t)));
            }
        }
        "draw:text-background" => {}
        _ => n.set_attr(k, Some(v)),
    }
}

fn line(n: &mut Node, k: &str, v: &str) {
    match k {
        "fo:keep-with-next" => n.set_attr(k, Some(if v == "true" { "always" } else if v == "false" { "auto" } else { v })),
        "style:break-inside" => n.set_attr("fo:keep-together", Some(if v == "avoid" { "always" } else { "auto" })),
        _ => n.set_attr(k, Some(v)),
    }
}

fn letters(n: &mut Node, k: &str, v: &str) {
    let mut set = |k: &str, v: &str| n.set_attr(k, Some(v));
    match k {
        "style:text-background-color" => set("fo:background-color", v),
        "style:text-underline" => {
            let (double, bold) = (v.contains("double"), v.starts_with("bold"));
            let style = match v.trim_start_matches("bold-") {
                "none" => "none",
                "dotted" => "dotted",
                "dash" => "dash",
                "long-dash" => "long-dash",
                "dot-dash" => "dot-dash",
                "dot-dot-dash" => "dot-dot-dash",
                "wave" | "small-wave" | "double-wave" => "wave",
                _ => "solid",
            };
            set("style:text-underline-style", style);
            if style != "none" {
                set("style:text-underline-type", if double { "double" } else { "single" });
                set("style:text-underline-width", if bold { "bold" } else { "auto" });
            }
        }
        "style:text-crossing-out" => {
            set("style:text-line-through-style", if v == "none" { "none" } else { "solid" });
            if v != "none" {
                set("style:text-line-through-type", if v == "double-line" { "double" } else { "single" });
            }
            match v {
                "slash" => set("style:text-line-through-text", "/"),
                "X" => set("style:text-line-through-text", "X"),
                "thick-line" => set("style:text-line-through-width", "bold"),
                _ => {}
            }
        }
        "style:text-relief" => set("style:font-relief", v),
        _ => set(k, v),
    }
}
