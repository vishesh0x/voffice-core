//! HTML export and import for the plain document model.
//!
//! [`to_html`] writes a self-contained page (pictures as `data:` URIs); with `xhtml = true` the page is well-formed XML
//! (XHTML 1.1 style), so the EPUB writer can reuse the same body markup through [`Renderer`].
//! [`from_html`] is a tolerant reader for real-world tag soup: unclosed tags, upper-case names, entities, comments, scripts.
//! It never panics, caps element nesting and runs in about linear time.

use super::mso::{self, Word};
use super::model::*;
use crate::doc::geo::Geo;
use crate::mht::{self, Part};
use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::Arc;

// ------------------------------------------------------------------------------------------------------------------------
// Shared helpers (also used by the EPUB writer)
// ------------------------------------------------------------------------------------------------------------------------

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding.
pub(crate) fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

/// Base64 decoder that accepts the standard and URL-safe alphabets, skips whitespace and stops at padding.
/// Returns `None` on any other character.
pub(crate) fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut buf, mut bits) = (0u32, 0u32);
    for &c in s.as_bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            b' ' | b'\t' | b'\n' | b'\r' | b'\x0c' => continue,
            _ => return None,
        };
        buf = (buf << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// File extension and media type for a picture, from its `ext` or, failing that, its first bytes.
pub(crate) fn image_type(img: &Image) -> Option<(&'static str, &'static str)> {
    let by_ext = match img.ext.trim_start_matches('.').to_ascii_lowercase().as_str() {
        "png" => Some(("png", "image/png")),
        "jpg" | "jpeg" | "jpe" => Some(("jpg", "image/jpeg")),
        "gif" => Some(("gif", "image/gif")),
        "svg" | "svgz" => Some(("svg", "image/svg+xml")),
        "webp" => Some(("webp", "image/webp")),
        "bmp" => Some(("bmp", "image/bmp")),
        _ => None,
    };
    by_ext.or_else(|| {
        let b = &img.bytes;
        if b.starts_with(b"\x89PNG") {
            Some(("png", "image/png"))
        } else if b.starts_with(&[0xFF, 0xD8]) {
            Some(("jpg", "image/jpeg"))
        } else if b.starts_with(b"GIF8") {
            Some(("gif", "image/gif"))
        } else if b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
            Some(("webp", "image/webp"))
        } else if b.starts_with(b"BM") {
            Some(("bmp", "image/bmp"))
        } else if b.windows(4).take(512).any(|w| w == b"<svg") {
            Some(("svg", "image/svg+xml"))
        } else {
            None
        }
    })
}

/// True for characters XML 1.0 allows in a document.
fn xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r') || (c >= ' ' && c != '\u{FFFE}' && c != '\u{FFFF}')
}

/// Escapes text for element content (drops characters XML cannot hold).
pub(crate) fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c if xml_char(c) => out.push(c),
            _ => {}
        }
    }
    out
}

/// Escapes text for a double-quoted attribute value.
pub(crate) fn esc_attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#10;"),
            '\t' => out.push_str("&#9;"),
            '\r' => {}
            c if xml_char(c) => out.push(c),
            _ => {}
        }
    }
    out
}

/// A bookmark name made into a valid XML id (NCName): other characters become `_`, and it starts with a letter or `_`.
pub(crate) fn sanitize_id(name: &str) -> String {
    let mut s: String =
        name.chars().map(|c| if c.is_alphanumeric() || matches!(c, '_' | '-' | '.') { c } else { '_' }).collect();
    if !s.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') {
        s.insert(0, '_');
    }
    s
}

/// A language tag reduced to letters, digits and hyphens.
pub(crate) fn sanitize_lang(lang: &str) -> String {
    lang.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(35).collect()
}

/// The id given to the heading (or title) at block `index` of the document.
pub(crate) fn heading_id(index: usize) -> String {
    format!("sec-{index}")
}

/// The text of a paragraph with tracked changes accepted.
pub(crate) fn accepted_text(p: &Paragraph) -> String {
    p.runs.iter().filter(|r| r.rev != 2).map(|r| r.text.as_str()).collect()
}

/// Accepted text with whitespace collapsed, for titles and tables of contents.
pub(crate) fn label_text(p: &Paragraph) -> String {
    accepted_text(p).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A link target that is safe to write: `#name` points at a bookmark id; script and data URLs are dropped.
pub(crate) fn safe_href(href: &str) -> Option<String> {
    if let Some(name) = href.strip_prefix('#') {
        return Some(format!("#{}", sanitize_id(name)));
    }
    let lower: String = href.trim_start().chars().filter(|c| !c.is_whitespace()).take(12).collect::<String>().to_ascii_lowercase();
    if lower.starts_with("javascript:") || lower.starts_with("vbscript:") || lower.starts_with("data:") || href.trim().is_empty() {
        return None;
    }
    Some(href.trim().to_string())
}

const SUP_DIGITS: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];

fn sup_value(c: char) -> Option<usize> {
    SUP_DIGITS.iter().position(|&d| d == c)
}

/// Note `n` written as superscript digits, as the editor marks it in the text.
pub(crate) fn note_mark(n: usize) -> String {
    n.to_string().chars().map(|d| SUP_DIGITS[d as usize - '0' as usize]).collect()
}

/// Splits text into plain pieces (note 0) and footnote marks of notes `1..=count`, like the Kotlin `Notes.split`.
pub(crate) fn split_notes(text: &str, count: usize) -> Vec<(&str, usize)> {
    if count == 0 {
        return vec![(text, 0)];
    }
    let mut out = Vec::new();
    let mut at = 0;
    let mut iter = text.char_indices().peekable();
    while let Some((i, c)) = iter.next() {
        if sup_value(c).is_none() {
            continue;
        }
        let mut end = i + c.len_utf8();
        let mut n: usize = sup_value(c).unwrap_or(0);
        let mut big = false;
        while let Some(&(j, d)) = iter.peek() {
            match sup_value(d) {
                Some(v) => {
                    n = n.saturating_mul(10).saturating_add(v);
                    if n > 1_000_000 {
                        big = true;
                    }
                    end = j + d.len_utf8();
                    iter.next();
                }
                None => break,
            }
        }
        if big || n < 1 || n > count {
            continue;
        }
        if i > at {
            out.push((&text[at..i], 0));
        }
        out.push((&text[i..end], n));
        at = end;
    }
    if at < text.len() || out.is_empty() {
        out.push((&text[at..], 0));
    }
    out
}

/// Number for CSS: at most two decimals, no trailing zeros.
fn num(v: f32) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let r = (v * 100.0).round() / 100.0;
    if r == 0.0 { "0".into() } else { format!("{r}") }
}

/// An ARGB colour as CSS (`#rrggbb`, or `rgba()` when partly transparent). Alpha 0 is read as opaque.
fn css_color(argb: u32) -> String {
    let a = argb >> 24;
    let (r, g, b) = ((argb >> 16) & 255, (argb >> 8) & 255, argb & 255);
    if a == 0 || a == 255 { format!("#{r:02x}{g:02x}{b:02x}") } else { format!("rgba({r},{g},{b},{})", num(a as f32 / 255.0)) }
}

fn border_css(side: &str, l: &BorderLine) -> Option<String> {
    if l.width <= 0.0 {
        return None;
    }
    let style = match l.style {
        1 => "double",
        2 => "dotted",
        3 => "dashed",
        _ => "solid",
    };
    let color = if l.color == 0 { "#000000".to_string() } else { css_color(l.color) };
    Some(format!("border-{side}:{}pt {style} {color}", num(l.width)))
}

fn borders_css(b: &Borders, css: &mut Vec<String>) {
    for (side, l) in [("top", &b.top), ("right", &b.right), ("bottom", &b.bottom), ("left", &b.left)] {
        css.extend(border_css(side, l));
    }
}

/// The style sheet of exported pages (also the EPUB's style.css). Holds no `<` or `&`, so it can sit in XHTML as is.
pub(crate) const STYLE_CSS: &str = "body { font-family: Georgia, 'Times New Roman', serif; line-height: 1.45; margin: 1em auto; max-width: 46em; padding: 0 1em; }
h1.title { font-size: 2.2em; margin-bottom: 0.2em; }
p.subtitle { font-size: 1.3em; color: #555555; margin-top: 0; }
blockquote { margin: 1em 2em; padding-left: 1em; border-left: 3px solid #cccccc; }
pre { font-family: 'Courier New', monospace; white-space: pre-wrap; background: #f4f4f4; padding: 0.5em; }
table { border-collapse: collapse; margin: 0.5em 0; }
td, th { vertical-align: top; padding: 2pt 4pt; }
th { text-align: left; }
div.image { margin: 0.5em 0; }
div.image img { max-width: 100%; height: auto; }
span.equation { font-family: 'Cambria Math', 'STIX Two Math', serif; font-style: italic; }
p.equation { text-align: center; }
sup.noteref a { text-decoration: none; }
.footnotes, .endnotes { font-size: 0.9em; border-top: 1px solid #999999; margin-top: 2em; }
div.section-break { page-break-before: always; }
";

// ------------------------------------------------------------------------------------------------------------------------
// Writer
// ------------------------------------------------------------------------------------------------------------------------

/// Writes the body markup of blocks. One renderer serves one output file (ids are kept unique within it).
pub(crate) struct Renderer<'a> {
    /// Well-formed XML output: underline and strike become styled spans instead of `<u>` / `<s>`.
    pub xhtml: bool,
    /// EPUB 3 output: note marks carry `epub:type="noteref"`.
    pub epub: bool,
    /// Number of footnotes in the document (superscript digits 1..=notes in the text are note marks).
    pub notes: usize,
    /// The `src` of a picture, or `None` to leave it out.
    pub image_src: &'a mut dyn FnMut(&Image) -> Option<String>,
    /// The `href` of a run's link, or `None` to write the text without a link.
    pub link_href: &'a dyn Fn(&str) -> Option<String>,
    /// Notes marked in the output so far, in order of first use.
    pub notes_used: Vec<usize>,
    /// Notes whose first mark carries the id `fnref{n}` (so a note can link back).
    pub note_ref_ids: HashSet<usize>,
    ids: HashSet<String>,
}

impl<'a> Renderer<'a> {
    pub(crate) fn new(
        xhtml: bool,
        epub: bool,
        notes: usize,
        image_src: &'a mut dyn FnMut(&Image) -> Option<String>,
        link_href: &'a dyn Fn(&str) -> Option<String>,
    ) -> Self {
        Renderer { xhtml, epub, notes, image_src, link_href, notes_used: Vec::new(), note_ref_ids: HashSet::new(), ids: HashSet::new() }
    }

    /// Reserves an id; false when it is already used in this file.
    pub(crate) fn claim_id(&mut self, id: &str) -> bool {
        self.ids.insert(id.to_string())
    }

    /// Writes `blocks`. `base` is the document index of `blocks[0]` (headings then get ids from [`heading_id`]);
    /// `None` inside table cells and shapes.
    pub(crate) fn blocks(&mut self, blocks: &[Block], base: Option<usize>, out: &mut String) {
        let mut lists: Vec<&'static str> = Vec::new();
        let mut i = 0;
        while i < blocks.len() {
            if let Block::Para(p) = &blocks[i] {
                if matches!(p.style, ParaStyle::Bullet | ParaStyle::Number) {
                    self.list_item(p, &mut lists, out);
                    i += 1;
                    continue;
                }
            }
            self.close_lists(&mut lists, 0, out);
            match &blocks[i] {
                Block::Para(p) if matches!(p.style, ParaStyle::Code | ParaStyle::Quote) => {
                    let style = p.style.clone();
                    let mut group = Vec::new();
                    while let Some(Block::Para(q)) = blocks.get(i) {
                        if q.style != style {
                            break;
                        }
                        group.push(q);
                        i += 1;
                    }
                    if style == ParaStyle::Code { self.pre(&group, out) } else { self.quote(&group, out) }
                    continue;
                }
                Block::Para(p) => self.para(p, base.map(|b| b + i), out),
                Block::Table(t) => self.table(t, out),
                Block::Image(im) => self.image(im, out),
                Block::Shape(s) => self.shape(s, out),
                Block::Equation(e) => {
                    out.push_str("<p class=\"equation\"><span class=\"equation\">");
                    out.push_str(&esc(e));
                    out.push_str("</span></p>\n");
                }
                Block::Section(_) => out.push_str("<div class=\"section-break\"></div>\n"),
            }
            i += 1;
        }
        self.close_lists(&mut lists, 0, out);
    }

    fn paras(&mut self, paras: &[Paragraph], out: &mut String) {
        let blocks: Vec<Block> = paras.iter().cloned().map(Block::Para).collect();
        self.blocks(&blocks, None, out);
    }

    fn close_lists(&mut self, lists: &mut Vec<&'static str>, keep: usize, out: &mut String) {
        while lists.len() > keep {
            let tag = lists.pop().unwrap_or("ul");
            out.push_str("</li>\n</");
            out.push_str(tag);
            out.push_str(">\n");
        }
    }

    /// Opens (or continues) nested `ul` / `ol` elements for a list paragraph; its `li` stays open for a deeper list.
    fn list_item(&mut self, p: &Paragraph, lists: &mut Vec<&'static str>, out: &mut String) {
        let tag = if p.style == ParaStyle::Number { "ol" } else { "ul" };
        let d = p.level.min(8) as usize;
        self.close_lists(lists, d + 1, out);
        if lists.len() == d + 1 && lists[d] != tag {
            self.close_lists(lists, d, out);
        }
        if lists.len() == d + 1 {
            out.push_str("</li>\n");
        } else {
            while lists.len() < d + 1 {
                out.push('<');
                out.push_str(tag);
                out.push_str(">\n");
                lists.push(tag);
                if lists.len() < d + 1 {
                    out.push_str("<li>");
                }
            }
        }
        out.push_str("<li");
        out.push_str(&self.para_attrs(p, None, None));
        out.push('>');
        self.bookmarks(p, out);
        self.runs(p, false, out);
    }

    /// ` id=".." class=".." style=".."` for a paragraph element.
    fn para_attrs(&mut self, p: &Paragraph, class: Option<&str>, id: Option<String>) -> String {
        let mut s = String::new();
        if let Some(id) = id {
            if self.claim_id(&id) {
                s.push_str(&format!(" id=\"{}\"", esc_attr(&id)));
            }
        }
        if let Some(c) = class {
            s.push_str(&format!(" class=\"{}\"", esc_attr(c)));
        }
        let mut css = Vec::new();
        match p.align {
            1 => css.push("text-align:center".to_string()),
            2 => css.push("text-align:right".to_string()),
            3 => css.push("text-align:justify".to_string()),
            _ => {}
        }
        if p.indent != 0.0 {
            css.push(format!("margin-left:{}pt", num(p.indent)));
        }
        if p.right_indent != 0.0 {
            css.push(format!("margin-right:{}pt", num(p.right_indent)));
        }
        if p.first_line != 0.0 {
            css.push(format!("text-indent:{}pt", num(p.first_line)));
        }
        if let Some(v) = p.before {
            css.push(format!("margin-top:{}pt", num(v)));
        }
        if let Some(v) = p.after {
            css.push(format!("margin-bottom:{}pt", num(v)));
        }
        if let Some(v) = p.line {
            if v > 0.0 {
                css.push(format!("line-height:{}", num(v)));
            }
        }
        if p.page_break_before {
            css.push("page-break-before:always".into());
        }
        borders_css(&p.borders, &mut css);
        if p.shading != 0 {
            css.push(format!("background-color:{}", css_color(p.shading)));
        }
        let t = accepted_text(p);
        if p.style != ParaStyle::Code && (t.contains("  ") || t.starts_with(' ') || t.ends_with(' ') || t.contains('\t')) {
            css.push("white-space:pre-wrap".into());
        }
        if !css.is_empty() {
            s.push_str(&format!(" style=\"{}\"", esc_attr(&css.join(";"))));
        }
        s
    }

    fn bookmarks(&mut self, p: &Paragraph, out: &mut String) {
        for b in &p.bookmarks {
            let id = sanitize_id(b);
            if self.claim_id(&id) {
                out.push_str(&format!("<a id=\"{}\"></a>", esc_attr(&id)));
            }
        }
    }

    fn para(&mut self, p: &Paragraph, index: Option<usize>, out: &mut String) {
        let custom;
        let (tag, class): (&str, Option<&str>) = match &p.style {
            ParaStyle::Title => ("h1", Some("title")),
            ParaStyle::Subtitle => ("p", Some("subtitle")),
            ParaStyle::Heading(l) => (["h1", "h2", "h3", "h4", "h5", "h6"][(*l).clamp(1, 6) as usize - 1], None),
            ParaStyle::Custom(id) => {
                custom = format!("style-{}", id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect::<String>());
                ("p", Some(custom.as_str()))
            }
            _ => ("p", None),
        };
        let id = match p.style {
            ParaStyle::Title | ParaStyle::Heading(_) => index.map(heading_id),
            _ => None,
        };
        out.push('<');
        out.push_str(tag);
        out.push_str(&self.para_attrs(p, class, id));
        out.push('>');
        self.bookmarks(p, out);
        if accepted_text(p).is_empty() {
            out.push_str("<br/>");
        } else {
            self.runs(p, false, out);
        }
        out.push_str("</");
        out.push_str(tag);
        out.push_str(">\n");
    }

    /// Consecutive code paragraphs as one `pre`, one line each.
    fn pre(&mut self, lines: &[&Paragraph], out: &mut String) {
        out.push_str("<pre");
        if let Some(first) = lines.first() {
            out.push_str(&self.para_attrs(first, None, None));
        }
        out.push('>');
        // A reader drops one newline right after <pre>; an empty first line needs an extra one.
        if lines.first().is_some_and(|p| accepted_text(p).is_empty()) {
            out.push('\n');
        }
        for (k, p) in lines.iter().enumerate() {
            if k > 0 {
                out.push('\n');
            }
            self.bookmarks(p, out);
            self.runs(p, true, out);
        }
        if lines.last().is_some_and(|p| accepted_text(p).is_empty()) {
            out.push('\n');
        }
        out.push_str("</pre>\n");
    }

    fn quote(&mut self, paras: &[&Paragraph], out: &mut String) {
        out.push_str("<blockquote>\n");
        for p in paras {
            out.push_str("<p");
            out.push_str(&self.para_attrs(p, None, None));
            out.push('>');
            self.bookmarks(p, out);
            if accepted_text(p).is_empty() { out.push_str("<br/>") } else { self.runs(p, false, out) }
            out.push_str("</p>\n");
        }
        out.push_str("</blockquote>\n");
    }

    /// The runs of a paragraph: deleted text dropped, runs with the same link share one `a`.
    pub(crate) fn runs(&mut self, p: &Paragraph, pre: bool, out: &mut String) {
        let runs: Vec<&Run> = p.runs.iter().filter(|r| r.rev != 2 && !r.text.is_empty()).collect();
        let mut k = 0;
        while k < runs.len() {
            let link = &runs[k].link;
            let mut j = k + 1;
            while j < runs.len() && runs[j].link == *link {
                j += 1;
            }
            match link.as_deref().and_then(|l| (self.link_href)(l)) {
                Some(href) => {
                    out.push_str(&format!("<a href=\"{}\">", esc_attr(&href)));
                    for r in &runs[k..j] {
                        self.run(r, true, pre, out);
                    }
                    out.push_str("</a>");
                }
                None => {
                    for r in &runs[k..j] {
                        self.run(r, false, pre, out);
                    }
                }
            }
            k = j;
        }
    }

    fn run(&mut self, r: &Run, in_link: bool, pre: bool, out: &mut String) {
        for (seg, n) in split_notes(&r.text, self.notes) {
            if n == 0 || in_link {
                self.formatted(r, seg, pre, out);
            } else {
                self.note_ref(n, out);
            }
        }
    }

    fn note_ref(&mut self, n: usize, out: &mut String) {
        if !self.notes_used.contains(&n) {
            self.notes_used.push(n);
        }
        let id = format!("fnref{n}");
        let id_attr = if !self.note_ref_ids.contains(&n) && self.claim_id(&id) {
            self.note_ref_ids.insert(n);
            format!(" id=\"{id}\"")
        } else {
            String::new()
        };
        let epub = if self.epub { " epub:type=\"noteref\"" } else { "" };
        out.push_str(&format!("<sup class=\"noteref\"><a{id_attr} href=\"#fn{n}\"{epub}>{n}</a></sup>"));
    }

    /// One piece of a run with its character formatting.
    fn formatted(&mut self, r: &Run, text: &str, pre: bool, out: &mut String) {
        let mut close: Vec<&'static str> = Vec::new();
        let mut css = Vec::new();
        if r.color != 0 {
            css.push(format!("color:{}", css_color(r.color)));
        }
        if r.highlight != 0 {
            css.push(format!("background-color:{}", css_color(r.highlight)));
        }
        if r.size > 0.0 {
            css.push(format!("font-size:{}pt", num(r.size)));
        }
        if let Some(f) = r.font.as_deref() {
            let f: String = f.chars().filter(|c| !matches!(c, '\'' | '"' | ';' | '\\' | '<' | '>' | '&')).collect();
            if !f.trim().is_empty() {
                css.push(format!("font-family:'{}'", f.trim()));
            }
        }
        if r.small_caps {
            css.push("font-variant:small-caps".into());
        }
        if r.all_caps {
            css.push("text-transform:uppercase".into());
        }
        if r.spacing != 0.0 {
            css.push(format!("letter-spacing:{}pt", num(r.spacing)));
        }
        if !css.is_empty() {
            out.push_str(&format!("<span style=\"{}\">", esc_attr(&css.join(";"))));
            close.push("</span>");
        }
        if r.bold {
            out.push_str("<b>");
            close.push("</b>");
        }
        if r.italic {
            out.push_str("<i>");
            close.push("</i>");
        }
        if r.underline != Underline::None {
            let extra = match r.underline {
                Underline::Double => "text-decoration-style:double",
                Underline::Dotted => "text-decoration-style:dotted",
                Underline::Dashed => "text-decoration-style:dashed",
                Underline::Wavy => "text-decoration-style:wavy",
                Underline::Thick => "text-decoration-thickness:0.15em",
                Underline::Words => "text-decoration-skip:spaces",
                _ => "",
            };
            if self.xhtml {
                let sep = if extra.is_empty() { "" } else { ";" };
                out.push_str(&format!("<span style=\"text-decoration:underline{sep}{extra}\">"));
                close.push("</span>");
            } else {
                if extra.is_empty() { out.push_str("<u>") } else { out.push_str(&format!("<u style=\"{extra}\">")) }
                close.push("</u>");
            }
        }
        if r.strike || r.double_strike {
            let extra = if r.double_strike { ";text-decoration-style:double" } else { "" };
            if self.xhtml {
                out.push_str(&format!("<span style=\"text-decoration:line-through{extra}\">"));
                close.push("</span>");
            } else {
                if r.double_strike { out.push_str("<s style=\"text-decoration-style:double\">") } else { out.push_str("<s>") }
                close.push("</s>");
            }
        }
        match r.vert {
            1 => {
                out.push_str("<sup>");
                close.push("</sup>");
            }
            2 => {
                out.push_str("<sub>");
                close.push("</sub>");
            }
            _ => {}
        }
        for c in text.chars() {
            match c {
                '\n' if !pre => out.push_str("<br/>"),
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                c if xml_char(c) => out.push(c),
                _ => {}
            }
        }
        for c in close.iter().rev() {
            out.push_str(c);
        }
    }

    fn table(&mut self, t: &Table, out: &mut String) {
        if t.rows.is_empty() {
            return;
        }
        let mut css = vec!["border-collapse:collapse".to_string()];
        if t.autofit == 2 {
            css.push("width:100%".into());
        }
        borders_css(&t.borders, &mut css);
        out.push_str(&format!("<table style=\"{}\">\n", esc_attr(&css.join(";"))));
        let cols = t.cols();
        if !t.widths.is_empty() && t.widths.len() == cols {
            let total: f32 = t.widths.iter().map(|w| w.max(0.0)).sum();
            if total > 0.0 {
                out.push_str("<colgroup>");
                for w in &t.widths {
                    out.push_str(&format!("<col style=\"width:{}%\"/>", num(w.max(0.0) / total * 100.0)));
                }
                out.push_str("</colgroup>\n");
            }
        }
        let head = t.rows.iter().take_while(|r| r.header).count();
        if head > 0 {
            out.push_str("<thead>\n");
            for r in &t.rows[..head] {
                self.row(t, r, true, out);
            }
            out.push_str("</thead>\n");
        }
        if head < t.rows.len() {
            out.push_str("<tbody>\n");
            for r in &t.rows[head..] {
                self.row(t, r, false, out);
            }
            out.push_str("</tbody>\n");
        }
        out.push_str("</table>\n");
    }

    fn row(&mut self, t: &Table, r: &TableRow, header: bool, out: &mut String) {
        if r.height > 0.0 {
            out.push_str(&format!("<tr style=\"height:{}pt\">", num(r.height)));
        } else {
            out.push_str("<tr>");
        }
        let tag = if header { "th" } else { "td" };
        for c in r.cells.iter().filter(|c| !c.covered) {
            out.push('<');
            out.push_str(tag);
            if c.col_span > 1 {
                out.push_str(&format!(" colspan=\"{}\"", c.col_span));
            }
            if c.row_span > 1 {
                out.push_str(&format!(" rowspan=\"{}\"", c.row_span));
            }
            let mut css = Vec::new();
            if c.shading != 0 {
                css.push(format!("background-color:{}", css_color(c.shading)));
            }
            match c.v_align {
                1 => css.push("vertical-align:middle".into()),
                2 => css.push("vertical-align:bottom".into()),
                _ => {}
            }
            match c.direction {
                1 => css.push("writing-mode:vertical-rl".into()),
                2 => css.push("writing-mode:vertical-rl;transform:rotate(180deg)".into()),
                _ => {}
            }
            if !c.borders.is_empty() {
                borders_css(&c.borders, &mut css);
            } else if t.inner.width > 0.0 {
                borders_css(&Borders::all(t.inner), &mut css);
            }
            if t.padding > 0.0 {
                css.push(format!("padding:{}pt", num(t.padding)));
            }
            if !css.is_empty() {
                out.push_str(&format!(" style=\"{}\"", esc_attr(&css.join(";"))));
            }
            out.push('>');
            let simple = c.paras.len() == 1 && {
                let p = &c.paras[0];
                Paragraph { runs: vec![], ..p.clone() } == Paragraph::default() && {
                    let t = accepted_text(p);
                    !(t.contains("  ") || t.starts_with(' ') || t.ends_with(' ') || t.contains('\t'))
                }
            };
            if simple {
                self.runs(&c.paras[0], false, out);
            } else if !c.paras.is_empty() {
                self.paras(&c.paras, out);
            }
            out.push_str("</");
            out.push_str(tag);
            out.push('>');
        }
        out.push_str("</tr>\n");
    }

    fn image(&mut self, im: &Image, out: &mut String) {
        let Some(src) = (self.image_src)(im) else { return };
        out.push_str(&format!("<div class=\"image\"><img src=\"{}\" alt=\"{}\"", esc_attr(&src), esc_attr(&im.alt)));
        if im.width_px > 0 && im.height_px > 0 {
            out.push_str(&format!(" width=\"{}\" height=\"{}\"", im.width_px, im.height_px));
        }
        let mut css = Vec::new();
        if im.frac > 0.0 {
            css.push(format!("width:{}%", num((im.frac * 100.0).min(100.0))));
        }
        if im.rotation != 0.0 {
            css.push(format!("transform:rotate({}deg)", num(im.rotation)));
        }
        if !css.is_empty() {
            out.push_str(&format!(" style=\"{}\"", css.join(";")));
        }
        out.push_str("/></div>\n");
    }

    fn shape(&mut self, s: &Shape, out: &mut String) {
        if s.paras.is_empty() && matches!(s.kind.as_str(), "line" | "arrow") {
            out.push_str("<hr class=\"shape-line\"/>\n");
            return;
        }
        let kind: String = s.kind.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let mut css = Vec::new();
        if s.width > 0.0 {
            css.push(format!("max-width:{}pt", num(s.width)));
        }
        if s.height > 0.0 {
            css.push(format!("min-height:{}pt", num(s.height)));
        }
        if s.fill != 0 {
            css.push(format!("background-color:{}", css_color(s.fill)));
        }
        if s.stroke != 0 || s.stroke_width > 0.0 {
            let w = if s.stroke_width > 0.0 { s.stroke_width } else { 1.0 };
            let c = if s.stroke == 0 { "#000000".to_string() } else { css_color(s.stroke) };
            css.push(format!("border:{}pt solid {c}", num(w)));
        }
        if kind == "ellipse" {
            css.push("border-radius:50%".into());
        } else if kind == "rounded" {
            css.push("border-radius:8pt".into());
        }
        css.push("padding:4pt".into());
        out.push_str(&format!("<div class=\"shape shape-{kind}\" style=\"{}\">\n", esc_attr(&css.join(";"))));
        self.paras(&s.paras, out);
        out.push_str("</div>\n");
    }
}

/// Note text as inline markup (line breaks become `<br/>`).
pub(crate) fn note_text_html(text: &str) -> String {
    esc(text).replace('\n', "<br/>")
}

/// A page title for the document: its title, else its first Title or heading paragraph, else "Document".
pub(crate) fn doc_title(doc: &Document) -> String {
    if !doc.title.trim().is_empty() {
        return doc.title.trim().to_string();
    }
    for b in &doc.blocks {
        if let Block::Para(p) = b {
            if matches!(p.style, ParaStyle::Title | ParaStyle::Heading(_)) {
                let t = label_text(p);
                if !t.is_empty() {
                    return t;
                }
            }
        }
    }
    "Document".into()
}

/// The document as one HTML page. `xhtml = true` gives well-formed XML (XHTML 1.1 style markup).
pub fn to_html(doc: &Document, xhtml: bool) -> String {
    let mut image_src = |im: &Image| -> Option<String> {
        let (_, mime) = image_type(im)?;
        if im.bytes.is_empty() {
            return None;
        }
        Some(format!("data:{mime};base64,{}", base64_encode(&im.bytes)))
    };
    let link_href = |h: &str| safe_href(h);
    let mut r = Renderer::new(xhtml, false, doc.footnotes.len(), &mut image_src, &link_href);
    let mut body = String::new();
    r.blocks(&doc.blocks, Some(0), &mut body);

    if !doc.footnotes.is_empty() {
        body.push_str("<div class=\"footnotes\">\n<ol>\n");
        for (k, t) in doc.footnotes.iter().enumerate() {
            let n = k + 1;
            let id = format!("fn{n}");
            let id_attr = if r.claim_id(&id) { format!(" id=\"{id}\"") } else { String::new() };
            body.push_str(&format!("<li{id_attr}>{}", note_text_html(t)));
            if r.note_ref_ids.contains(&n) {
                body.push_str(&format!(" <a class=\"backref\" href=\"#fnref{n}\">\u{21A9}</a>"));
            }
            body.push_str("</li>\n");
        }
        body.push_str("</ol>\n</div>\n");
    }
    if !doc.endnotes.is_empty() {
        // Numbered i, ii, iii, as the marks in the text.
        body.push_str("<div class=\"endnotes\">\n<ol type=\"i\">\n");
        for (k, t) in doc.endnotes.iter().enumerate() {
            let id = format!("en{}", k + 1);
            let id_attr = if r.claim_id(&id) { format!(" id=\"{id}\"") } else { String::new() };
            body.push_str(&format!("<li{id_attr}>{}</li>\n", note_text_html(t)));
        }
        body.push_str("</ol>\n</div>\n");
    }

    let lang = match sanitize_lang(&doc.language) {
        l if l.is_empty() => "en".to_string(),
        l => l,
    };
    let mut out = String::with_capacity(body.len() + 2048);
    if xhtml {
        out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        out.push_str("<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.1//EN\" \"http://www.w3.org/TR/xhtml11/DTD/xhtml11.dtd\">\n");
        out.push_str(&format!("<html xmlns=\"http://www.w3.org/1999/xhtml\" xml:lang=\"{lang}\">\n<head>\n"));
        out.push_str("<meta http-equiv=\"Content-Type\" content=\"application/xhtml+xml; charset=utf-8\"/>\n");
    } else {
        out.push_str(&format!("<!DOCTYPE html>\n<html lang=\"{lang}\">\n<head>\n<meta charset=\"utf-8\"/>\n"));
        out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"/>\n");
    }
    out.push_str(&format!("<title>{}</title>\n", esc(&doc_title(doc))));
    if !doc.author.trim().is_empty() {
        out.push_str(&format!("<meta name=\"author\" content=\"{}\"/>\n", esc_attr(doc.author.trim())));
    }
    out.push_str("<style type=\"text/css\">\n");
    out.push_str(STYLE_CSS);
    out.push_str("</style>\n</head>\n<body>\n");
    out.push_str(&body);
    out.push_str("</body>\n</html>\n");
    out
}

// ------------------------------------------------------------------------------------------------------------------------
// Reader
// ------------------------------------------------------------------------------------------------------------------------

/// Deepest element nesting the reader follows; deeper start tags are ignored (their text is still read).
const MAX_DEPTH: usize = 200;
/// Largest number of table cells (spans included) a table may expand to; beyond it spans are dropped.
const MAX_TABLE_CELLS: usize = 1_000_000;

/// Reads HTML (tag soup welcome) into a document. Never panics.
pub fn from_html(src: &str) -> Document {
    read(src, Vec::new())
}

/// Reads a web page that is one file with its pictures and headers.
pub(crate) fn from_mail(mut parts: Vec<Part>) -> Document {
    let Some(k) = parts.iter().position(|p| p.kind.starts_with("text/html") || p.kind.starts_with("application/xhtml")) else { return Document::default() };
    let page = parts.remove(k);
    read(&page_text(&page), parts)
}

/// The text of a part. The head of the part names its letters where the page itself does not.
fn page_text(p: &Part) -> String {
    let named = String::from_utf8_lossy(&p.data[..p.data.len().min(4096)]).to_ascii_lowercase().contains("charset=");
    let label = p.kind.split("charset=").nth(1).map(|c| c.trim_matches(['"', ' ', '\'']).split([';', '"']).next().unwrap_or_default().to_string());
    match label.filter(|_| !named) {
        Some(l) => crate::office_logic::decode_html(&[format!("<!--charset={l} -->").as_bytes(), &p.data].concat()),
        None => crate::office_logic::decode_html(&p.data),
    }
}

fn read(src: &str, files: Vec<Part>) -> Document {
    let src = if src.contains('\r') { Cow::Owned(src.replace("\r\n", "\n").replace('\r', "\n")) } else { Cow::Borrowed(src) };
    let word = mso::is_word(&src).then(Box::<Word>::default);
    let mut b = Builder { word, files, ..Default::default() };
    tokenize(&src, &mut b);
    b.finish()
}

// ---------- tokenizer ----------

fn is_name_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b':' | b'-' | b'_' | b'.')
}

/// What takes the parts of a page.
pub(crate) trait Reader {
    fn start(&mut self, name: &str, attrs: Vec<(String, String)>, self_closing: bool);
    fn end(&mut self, name: &str);
    fn text(&mut self, t: &str);
    fn title(&mut self, _: &str) {}
    /// The text of a <style>.
    fn css(&mut self, _: &str) {}
    /// The text of a remark.
    fn remark(&mut self, _: &str) {}
    /// `<![if cond]>`: only Word knows such marks, and browsers show what stands in them. True: this reader leaves it out.
    fn leaves_out(&self, _cond: &str) -> bool {
        false
    }
}

impl Reader for Builder {
    fn start(&mut self, name: &str, attrs: Vec<(String, String)>, self_closing: bool) {
        Builder::start(self, name, attrs, self_closing);
    }
    fn end(&mut self, name: &str) {
        Builder::end(self, name);
    }
    fn text(&mut self, t: &str) {
        Builder::text(self, t);
    }
    fn title(&mut self, t: &str) {
        Builder::title(self, t);
    }
    fn css(&mut self, t: &str) {
        if let Some(w) = &mut self.word {
            w.add_css(t);
        }
    }
    fn remark(&mut self, t: &str) {
        // Word writes the properties of the document in a remark.
        if self.word.is_some() && self.doc.author.is_empty() {
            if let Some(a) = t.split("<o:Author>").nth(1).and_then(|a| a.split("</o:Author>").next()) {
                self.doc.author = decode_entities(a).trim().to_string();
            }
        }
    }
    fn leaves_out(&self, cond: &str) -> bool {
        self.word.is_some() && matches!(cond, "!supportMisalignedColumns" | "!supportMisalignedRows" | "!supportFootnotes" | "!supportEndnotes")
    }
}

/// Splits the source into start tags, end tags and text, and hands them to the reader.
pub(crate) fn tokenize(src: &str, b: &mut impl Reader) {
    let bytes = src.as_bytes();
    let lower = src.to_ascii_lowercase();
    let n = bytes.len();
    let mut i = 0;
    while i < n {
        if bytes[i] != b'<' {
            let j = src[i..].find('<').map_or(n, |k| i + k);
            b.text(&decode_entities(&src[i..j]));
            i = j;
            continue;
        }
        let rest = &src[i..];
        if rest.starts_with("<!--") {
            if rest.starts_with("<!-->") {
                i += 5;
            } else if rest.starts_with("<!--->") {
                i += 6;
            } else {
                let end = src[i + 4..].find("-->").map_or(n, |k| i + 4 + k);
                b.remark(&src[i + 4..end]);
                i = (end + 3).min(n);
            }
            continue;
        }
        if rest.starts_with("<![CDATA[") {
            let end = src[i + 9..].find("]]>").map_or(n, |k| i + 9 + k);
            b.text(&src[i + 9..end]);
            i = (end + 3).min(n);
            continue;
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            let end = src[i..].find('>').map_or(n, |k| i + k + 1);
            let out = rest.strip_prefix("<![if ").and_then(|c| c.split(']').next()).is_some_and(|c| b.leaves_out(c.trim()));
            i = if out { src[end..].find("<![endif]").map_or(n, |k| end + k) } else { end };
            continue;
        }
        if rest.starts_with("</") {
            let mut j = i + 2;
            while j < n && is_name_char(bytes[j]) {
                j += 1;
            }
            let name = &lower[i + 2..j];
            i = src[j..].find('>').map_or(n, |k| j + k + 1);
            if !name.is_empty() {
                b.end(name);
            }
            continue;
        }
        if i + 1 < n && bytes[i + 1].is_ascii_alphabetic() {
            let mut j = i + 1;
            while j < n && is_name_char(bytes[j]) {
                j += 1;
            }
            let name = lower[i + 1..j].to_string();
            let Some((attrs, self_closing, end)) = parse_attrs(src, &lower, j) else {
                break; // an unterminated tag swallows the rest, as in browsers
            };
            i = end;
            b.start(&name, attrs, self_closing);
            if !self_closing && matches!(name.as_str(), "script" | "style" | "title" | "textarea" | "xmp" | "iframe" | "noembed" | "noframes" | "plaintext") {
                let close = format!("</{name}");
                let k = if name == "plaintext" { n } else { lower[i..].find(&close).map_or(n, |k| i + k) };
                match name.as_str() {
                    "title" => b.title(&decode_entities(&src[i..k])),
                    "xmp" | "plaintext" => b.text(&src[i..k]),
                    "style" => b.css(&src[i..k]),
                    _ => {}
                }
                i = k;
            }
            continue;
        }
        b.text("<");
        i += 1;
    }
}

/// A start tag's attributes, whether it closed itself (`/>`), and the index after its `>`.
type TagEnd = (Vec<(String, String)>, bool, usize);

/// Reads the attributes of a start tag from `i` (just after its name); `None` when the tag never ends.
fn parse_attrs(src: &str, lower: &str, mut i: usize) -> Option<TagEnd> {
    let bytes = src.as_bytes();
    let n = bytes.len();
    let mut attrs: Vec<(String, String)> = Vec::new();
    let mut self_closing = false;
    loop {
        while i < n && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            self_closing = bytes[i] == b'/';
            i += 1;
        }
        if i >= n {
            return None;
        }
        if bytes[i] == b'>' {
            return Some((attrs, self_closing, i + 1));
        }
        self_closing = false;
        let start = i;
        while i < n && !bytes[i].is_ascii_whitespace() && !matches!(bytes[i], b'=' | b'>' | b'/') {
            i += 1;
        }
        if i == start {
            i += 1; // a stray '=' or similar
            continue;
        }
        let name = lower[start..i].to_string();
        while i < n && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < n && bytes[i] == b'=' {
            i += 1;
            while i < n && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < n && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let q = bytes[i] as char;
                let end = src[i + 1..].find(q).map(|k| i + 1 + k)?;
                value = decode_entities(&src[i + 1..end]).into_owned();
                i = end + 1;
            } else {
                let vs = i;
                while i < n && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                    i += 1;
                }
                value = decode_entities(&src[vs..i]).into_owned();
            }
        }
        if !attrs.iter().any(|(k, _)| *k == name) {
            attrs.push((name, value));
        }
    }
}

/// Named entities beyond Latin-1.
fn named_entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" | "AMP" => '&',
        "lt" | "LT" => '<',
        "gt" | "GT" => '>',
        "quot" | "QUOT" => '"',
        "apos" => '\'',
        "nbsp" => '\u{A0}',
        "ensp" => '\u{2002}',
        "emsp" => '\u{2003}',
        "thinsp" => '\u{2009}',
        "zwnj" => '\u{200C}',
        "zwj" => '\u{200D}',
        "lrm" => '\u{200E}',
        "rlm" => '\u{200F}',
        "ndash" => '–',
        "mdash" => '—',
        "lsquo" => '‘',
        "rsquo" => '’',
        "sbquo" => '‚',
        "ldquo" => '“',
        "rdquo" => '”',
        "bdquo" => '„',
        "dagger" => '†',
        "Dagger" => '‡',
        "bull" => '•',
        "hellip" => '…',
        "permil" => '‰',
        "prime" => '′',
        "Prime" => '″',
        "lsaquo" => '‹',
        "rsaquo" => '›',
        "oline" => '‾',
        "frasl" => '⁄',
        "euro" => '€',
        "trade" => '™',
        "larr" => '←',
        "uarr" => '↑',
        "rarr" => '→',
        "darr" => '↓',
        "harr" => '↔',
        "crarr" => '↵',
        "lArr" => '⇐',
        "rArr" => '⇒',
        "hArr" => '⇔',
        "forall" => '∀',
        "part" => '∂',
        "exist" => '∃',
        "empty" => '∅',
        "nabla" => '∇',
        "isin" => '∈',
        "notin" => '∉',
        "ni" => '∋',
        "prod" => '∏',
        "sum" => '∑',
        "minus" => '−',
        "lowast" => '∗',
        "radic" => '√',
        "prop" => '∝',
        "infin" => '∞',
        "ang" => '∠',
        "and" => '∧',
        "or" => '∨',
        "cap" => '∩',
        "cup" => '∪',
        "int" => '∫',
        "there4" => '∴',
        "sim" => '∼',
        "cong" => '≅',
        "asymp" => '≈',
        "ne" => '≠',
        "equiv" => '≡',
        "le" => '≤',
        "ge" => '≥',
        "sub" => '⊂',
        "sup" => '⊃',
        "sube" => '⊆',
        "supe" => '⊇',
        "oplus" => '⊕',
        "otimes" => '⊗',
        "perp" => '⊥',
        "sdot" => '⋅',
        "loz" => '◊',
        "spades" => '♠',
        "clubs" => '♣',
        "hearts" => '♥',
        "diams" => '♦',
        "OElig" => 'Œ',
        "oelig" => 'œ',
        "Scaron" => 'Š',
        "scaron" => 'š',
        "Yuml" => 'Ÿ',
        "fnof" => 'ƒ',
        "circ" => 'ˆ',
        "tilde" => '˜',
        "Alpha" => 'Α',
        "Beta" => 'Β',
        "Gamma" => 'Γ',
        "Delta" => 'Δ',
        "Theta" => 'Θ',
        "Lambda" => 'Λ',
        "Pi" => 'Π',
        "Sigma" => 'Σ',
        "Phi" => 'Φ',
        "Psi" => 'Ψ',
        "Omega" => 'Ω',
        "alpha" => 'α',
        "beta" => 'β',
        "gamma" => 'γ',
        "delta" => 'δ',
        "epsilon" => 'ε',
        "zeta" => 'ζ',
        "eta" => 'η',
        "theta" => 'θ',
        "iota" => 'ι',
        "kappa" => 'κ',
        "lambda" => 'λ',
        "mu" => 'μ',
        "nu" => 'ν',
        "xi" => 'ξ',
        "omicron" => 'ο',
        "pi" => 'π',
        "rho" => 'ρ',
        "sigmaf" => 'ς',
        "sigma" => 'σ',
        "tau" => 'τ',
        "upsilon" => 'υ',
        "phi" => 'φ',
        "chi" => 'χ',
        "psi" => 'ψ',
        "omega" => 'ω',
        _ => {
            // Latin-1 names in code point order from U+00A1.
            const LATIN1: [&str; 95] = [
                "iexcl", "cent", "pound", "curren", "yen", "brvbar", "sect", "uml", "copy", "ordf", "laquo", "not", "shy", "reg",
                "macr", "deg", "plusmn", "sup2", "sup3", "acute", "micro", "para", "middot", "cedil", "sup1", "ordm", "raquo",
                "frac14", "frac12", "frac34", "iquest", "Agrave", "Aacute", "Acirc", "Atilde", "Auml", "Aring", "AElig", "Ccedil",
                "Egrave", "Eacute", "Ecirc", "Euml", "Igrave", "Iacute", "Icirc", "Iuml", "ETH", "Ntilde", "Ograve", "Oacute",
                "Ocirc", "Otilde", "Ouml", "times", "Oslash", "Ugrave", "Uacute", "Ucirc", "Uuml", "Yacute", "THORN", "szlig",
                "agrave", "aacute", "acirc", "atilde", "auml", "aring", "aelig", "ccedil", "egrave", "eacute", "ecirc", "euml",
                "igrave", "iacute", "icirc", "iuml", "eth", "ntilde", "ograve", "oacute", "ocirc", "otilde", "ouml", "divide",
                "oslash", "ugrave", "uacute", "ucirc", "uuml", "yacute", "thorn", "yuml",
            ];
            let k = LATIN1.iter().position(|&e| e == name)?;
            return char::from_u32(0xA1 + k as u32);
        }
    })
}

/// Decodes `&name;`, `&#123;` and `&#x1F;` references; unknown ones stay as written.
fn decode_entities(s: &str) -> Cow<'_, str> {
    if !s.contains('&') {
        return Cow::Borrowed(s);
    }
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let mut last = 0;
    while let Some(k) = s[i..].find('&') {
        let amp = i + k;
        out.push_str(&s[last..amp]);
        let mut j = amp + 1;
        let mut decoded: Option<char> = None;
        if j < bytes.len() && bytes[j] == b'#' {
            j += 1;
            let hex = j < bytes.len() && (bytes[j] == b'x' || bytes[j] == b'X');
            if hex {
                j += 1;
            }
            let ds = j;
            while j < bytes.len() && j - ds < 10 && (if hex { bytes[j].is_ascii_hexdigit() } else { bytes[j].is_ascii_digit() }) {
                j += 1;
            }
            if j > ds {
                let v = u32::from_str_radix(&s[ds..j], if hex { 16 } else { 10 }).unwrap_or(0xFFFD);
                let v = match v {
                    0x80..=0x9F => windows_1252(v),
                    0 => 0xFFFD,
                    v => v,
                };
                decoded = Some(char::from_u32(v).unwrap_or('\u{FFFD}'));
                if j < bytes.len() && bytes[j] == b';' {
                    j += 1;
                }
            }
        } else {
            let ns = j;
            while j < bytes.len() && j - ns < 32 && bytes[j].is_ascii_alphanumeric() {
                j += 1;
            }
            let name = &s[ns..j];
            if j < bytes.len() && bytes[j] == b';' {
                if let Some(c) = named_entity(name) {
                    decoded = Some(c);
                    j += 1;
                }
            } else if matches!(name, "amp" | "lt" | "gt" | "quot" | "nbsp" | "copy" | "reg" | "AMP" | "LT" | "GT") {
                decoded = named_entity(name);
            }
        }
        match decoded {
            Some(c) => {
                out.push(c);
                last = j;
                i = j;
            }
            None => {
                out.push('&');
                last = amp + 1;
                i = amp + 1;
            }
        }
    }
    out.push_str(&s[last..]);
    Cow::Owned(out)
}

/// Code points 0x80–0x9F in numeric references mean Windows-1252 characters (as browsers read them).
fn windows_1252(v: u32) -> u32 {
    const MAP: [u32; 32] = [
        0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x8D, 0x017D, 0x8F,
        0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
    ];
    MAP[(v - 0x80) as usize]
}

// ---------- CSS values ----------

/// Parses a `style` attribute into lower-case property names and trimmed values.
pub(crate) fn css_decls(style: &str) -> Vec<(String, String)> {
    style
        .split(';')
        .filter_map(|d| {
            let (k, v) = d.split_once(':')?;
            let v = v.trim();
            let v = v.strip_suffix("!important").unwrap_or(v).trim();
            Some((k.trim().to_ascii_lowercase(), v.to_string()))
        })
        .collect()
}

/// A value of a style with quotes and with letters behind back slashes: "\#\,\#\#0\.00", \@, 0022.
pub(crate) fn css_text(v: &str) -> String {
    let v = v.trim();
    let v = v.strip_prefix('"').and_then(|x| x.strip_suffix('"')).unwrap_or(v);
    let ch: Vec<char> = v.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < ch.len() {
        if ch[i] != '\\' {
            out.push(ch[i]);
            i += 1;
            continue;
        }
        let hex: String = ch[i + 1..].iter().take(4).take_while(|c| c.is_ascii_hexdigit()).collect();
        if hex.len() == 4 {
            out.extend(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32));
            i += 5;
        } else {
            out.extend(ch.get(i + 1));
            i += 2;
        }
    }
    out
}

/// A CSS length in points (`pt`, `px`, `em`, `in`, `cm`, `mm`, `pc`; a bare number is taken as px).
pub(crate) fn css_len(v: &str) -> Option<f32> {
    let v = v.trim().to_ascii_lowercase();
    let split = v.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+')).unwrap_or(v.len());
    let n: f32 = v[..split].parse().ok()?;
    if !n.is_finite() {
        return None;
    }
    let f = match v[split..].trim() {
        "pt" => 1.0,
        "px" | "" => 0.75,
        "em" | "rem" => 12.0,
        "in" => 72.0,
        "cm" => 72.0 / 2.54,
        "mm" => 72.0 / 25.4,
        "pc" => 12.0,
        _ => return None,
    };
    Some(n * f)
}

/// A CSS colour as opaque (or translucent) ARGB; `None` for transparent or unknown values.
pub(crate) fn css_colour(v: &str) -> Option<u32> {
    let v = v.trim().to_ascii_lowercase();
    if let Some(h) = v.strip_prefix('#') {
        if !h.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let x = |s: &str| u32::from_str_radix(s, 16).ok();
        return match h.len() {
            3 | 4 => {
                let d: Vec<u32> = h.chars().filter_map(|c| c.to_digit(16)).map(|d| d * 17).collect();
                let a = if h.len() == 4 { d[3] } else { 255 };
                if a == 0 { None } else { Some(a << 24 | d[0] << 16 | d[1] << 8 | d[2]) }
            }
            6 => Some(0xFF00_0000 | x(h)?),
            8 => {
                let a = x(&h[6..8])?;
                if a == 0 { None } else { Some(a << 24 | x(&h[..6])?) }
            }
            _ => None,
        };
    }
    if let Some(args) = v.strip_prefix("rgba(").or_else(|| v.strip_prefix("rgb(")) {
        let args = args.trim_end_matches(')');
        let parts: Vec<&str> = args.split(|c: char| c == ',' || c == '/' || c.is_whitespace()).filter(|s| !s.is_empty()).collect();
        if parts.len() < 3 {
            return None;
        }
        let ch = |s: &str| -> Option<u32> {
            Some(if let Some(p) = s.strip_suffix('%') { (p.parse::<f32>().ok()? * 2.55).round().clamp(0.0, 255.0) as u32 } else { s.parse::<f32>().ok()?.round().clamp(0.0, 255.0) as u32 })
        };
        let a = match parts.get(3) {
            Some(s) => {
                let f = if let Some(p) = s.strip_suffix('%') { p.parse::<f32>().ok()? / 100.0 } else { s.parse::<f32>().ok()? };
                (f.clamp(0.0, 1.0) * 255.0).round() as u32
            }
            None => 255,
        };
        if a == 0 {
            return None;
        }
        return Some(a << 24 | ch(parts[0])? << 16 | ch(parts[1])? << 8 | ch(parts[2])?);
    }
    let rgb = match v.as_str() {
        "black" => 0x000000,
        "white" => 0xFFFFFF,
        "red" => 0xFF0000,
        "green" => 0x008000,
        "lime" => 0x00FF00,
        "blue" => 0x0000FF,
        "yellow" => 0xFFFF00,
        "cyan" | "aqua" => 0x00FFFF,
        "magenta" | "fuchsia" => 0xFF00FF,
        "gray" | "grey" => 0x808080,
        "silver" => 0xC0C0C0,
        "maroon" => 0x800000,
        "olive" => 0x808000,
        "navy" => 0x000080,
        "purple" => 0x800080,
        "teal" => 0x008080,
        "orange" => 0xFFA500,
        "pink" => 0xFFC0CB,
        "brown" => 0xA52A2A,
        "gold" => 0xFFD700,
        "darkred" => 0x8B0000,
        "darkgreen" => 0x006400,
        "darkblue" => 0x00008B,
        "lightgray" | "lightgrey" => 0xD3D3D3,
        "darkgray" | "darkgrey" => 0xA9A9A9,
        "lightblue" => 0xADD8E6,
        "lightgreen" => 0x90EE90,
        "lightyellow" => 0xFFFFE0,
        "violet" => 0xEE82EE,
        "indigo" => 0x4B0082,
        other => crate::slides::theme::named(&other.replace("grey", "gray"))? & 0xFF_FFFF,
    };
    Some(0xFF00_0000 | rgb)
}

/// The colour of a `background` / `background-color` value (the whole value, or its first word for a shorthand).
pub(crate) fn css_background(v: &str) -> Option<u32> {
    css_colour(v).or_else(|| v.split_whitespace().find_map(css_colour))
}

/// Border shorthand (`1pt solid #000`) as a border line.
pub(crate) fn css_border(v: &str) -> BorderLine {
    let mut l = BorderLine { width: 0.75, color: 0xFF00_0000, style: 0 };
    let mut none = false;
    for tok in v.split_whitespace() {
        let t = tok.to_ascii_lowercase();
        match t.as_str() {
            "none" | "hidden" => none = true,
            "solid" | "groove" | "ridge" | "inset" | "outset" => l.style = 0,
            "double" => l.style = 1,
            "dotted" => l.style = 2,
            "dashed" => l.style = 3,
            "thin" => l.width = 0.5,
            "medium" => l.width = 1.5,
            "thick" => l.width = 3.0,
            _ => {
                if let Some(w) = css_len(&t) {
                    l.width = w;
                } else if let Some(c) = css_colour(&t) {
                    l.color = c;
                }
            }
        }
    }
    if none || l.width <= 0.0 { BorderLine::default() } else { l }
}

fn align_word(v: &str) -> Option<u8> {
    match v.trim().to_ascii_lowercase().as_str() {
        "left" | "start" => Some(0),
        "center" | "middle" => Some(1),
        "right" | "end" => Some(2),
        "justify" => Some(3),
        _ => None,
    }
}

// ---------- builder ----------

/// Paragraph-level settings read from one block element.
#[derive(Debug, Clone, Default)]
struct BlockProps {
    align: Option<u8>,
    style: Option<ParaStyle>,
    equation: bool,
    indent: f32,
    right_indent: f32,
    first_line: f32,
    before: Option<f32>,
    after: Option<f32>,
    line: Option<f32>,
    page_break: bool,
    borders: Borders,
    shading: u32,
    /// What a page of Word says more.
    word: Option<Box<WordProps>>,
}

#[derive(Debug, Clone, Default)]
struct WordProps {
    /// Left and first-line indent, where the page gives them.
    left: Option<f32>,
    first: Option<f32>,
    geo: Geo,
    list: Option<mso::ListRef>,
    /// A paragraph of a list by its class only.
    list_class: bool,
    padding: [f32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum NoteKind {
    Foot,
    End,
    /// The notes of Word with their number in the page, footnotes and endnotes.
    WordFoot(usize),
    WordEnd(usize),
    Comment(usize),
}

#[derive(Debug)]
struct Elem {
    name: String,
    /// The character format of text inside this element.
    fmt: Run,
    hidden: bool,
    /// White space is kept as written (pre, white-space: pre...).
    preserve: bool,
    block: bool,
    props: Option<Box<BlockProps>>,
    notes: Option<NoteKind>,
    /// The mark of a list item that Word writes as text.
    mark: bool,
    /// Spaces that Word keeps: the hard ones are plain.
    spaces: bool,
    /// The text of a comment stands on this text: its number and where the text begins.
    quote: Option<(usize, usize)>,
}

#[derive(Debug, Default)]
struct ParaB {
    para: Paragraph,
    equation: bool,
    /// Created by a `<br>`: kept even when empty.
    explicit: bool,
    /// Just after a line break: leading spaces are dropped.
    line_start: bool,
    /// The comments on it, by their number in the page.
    comments: Vec<usize>,
    word: Option<WordProps>,
    mark: String,
}

#[derive(Debug, Default)]
struct CellB {
    paras: Vec<Paragraph>,
    rs: u32,
    cs: u32,
    shading: u32,
    v_align: u8,
    th: bool,
    borders: Borders,
}

#[derive(Debug, Default)]
struct RowB {
    cells: Vec<CellB>,
    header: bool,
    height: f32,
}

#[derive(Debug, Default)]
struct TableB {
    rows: Vec<RowB>,
    row: Option<RowB>,
    cell: Option<CellB>,
    in_thead: bool,
    widths: Vec<f32>,
    /// The width that each cell asks for, by row, with the columns that it covers.
    asked: Vec<Vec<(f32, u32)>>,
    borders: Borders,
    padding: f32,
}

impl TableB {
    /// The widths of the columns from a row that has each of them in a cell of its own.
    fn asked_widths(asked: &[Vec<(f32, u32)>], cols: usize) -> Option<Vec<f32>> {
        let row = asked.iter().find(|r| r.len() == cols && r.iter().all(|c| c.0 > 0.0 && c.1 == 1))?;
        Some(row.iter().map(|c| c.0).collect())
    }

    fn end_cell(&mut self) {
        if let Some(c) = self.cell.take() {
            let in_thead = self.in_thead;
            self.row.get_or_insert_with(|| RowB { header: in_thead, ..Default::default() }).cells.push(c);
        }
    }
    fn end_row(&mut self) {
        self.end_cell();
        if let Some(r) = self.row.take() {
            self.rows.push(r);
        }
    }

    /// Lays the cells out on a grid (spans, covered cells, ragged rows padded).
    fn build(mut self) -> Option<Table> {
        self.end_row();
        let nrows = self.rows.len();
        if nrows == 0 {
            return None;
        }
        let mut area = 0usize;
        for (r, row) in self.rows.iter_mut().enumerate() {
            for c in &mut row.cells {
                let left = (nrows - r) as u32;
                c.rs = if c.rs == 0 { left } else { c.rs.min(left) };
                c.cs = c.cs.clamp(1, 1000);
                area = area.saturating_add(c.rs as usize * c.cs as usize);
            }
        }
        if area > MAX_TABLE_CELLS {
            for row in &mut self.rows {
                for c in &mut row.cells {
                    c.rs = 1;
                    c.cs = 1;
                }
            }
        }
        let mut grid: Vec<Vec<Option<Cell>>> = (0..nrows).map(|_| Vec::new()).collect();
        let mut headers = Vec::with_capacity(nrows);
        let mut heights = Vec::with_capacity(nrows);
        for (r, row) in self.rows.into_iter().enumerate() {
            headers.push(row.header || (!row.cells.is_empty() && row.cells.iter().all(|c| c.th)));
            heights.push(row.height);
            let mut c = 0usize;
            for cb in row.cells {
                while grid[r].get(c).is_some_and(|x| x.is_some()) {
                    c += 1;
                }
                // A span never runs over a cell already placed by a row span from above.
                let mut cs = 0usize;
                while cs < cb.cs as usize && grid[r].get(c + cs).is_none_or(|x| x.is_none()) {
                    cs += 1;
                }
                let cs = cs.max(1);
                let rs = cb.rs.max(1) as usize;
                for (rr, line) in grid.iter_mut().enumerate().skip(r).take(rs) {
                    if line.len() < c + cs {
                        line.resize_with(c + cs, || None);
                    }
                    for (cc, slot) in line.iter_mut().enumerate().skip(c).take(cs) {
                        if rr == r && cc == c {
                            continue;
                        }
                        if slot.is_none() {
                            *slot = Some(Cell { covered: true, ..Default::default() });
                        }
                    }
                }
                grid[r][c] = Some(Cell {
                    paras: cb.paras,
                    row_span: rs as u32,
                    col_span: cs as u32,
                    covered: false,
                    shading: cb.shading,
                    v_align: cb.v_align,
                    direction: 0,
                    borders: cb.borders,
                });
                c += cs;
            }
        }
        let width = grid.iter().map(|r| r.len()).max().unwrap_or(0);
        if width == 0 {
            return None;
        }
        let mut rows: Vec<TableRow> = grid
            .into_iter()
            .enumerate()
            .map(|(r, line)| {
                let mut cells: Vec<Cell> = line.into_iter().map(|c| c.unwrap_or_default()).collect();
                cells.resize_with(width, Cell::default);
                TableRow { cells, header: headers[r], height: heights[r] }
            })
            .collect();
        let mut t = Table { widths: Vec::new(), borders: self.borders, padding: self.padding, ..Default::default() };
        if self.widths.is_empty() {
            t.widths = Self::asked_widths(&self.asked, width).unwrap_or_default();
        } else if self.widths.len() == width && self.widths.iter().all(|w| *w > 0.0) {
            t.widths = self.widths;
        }
        // The same border on every cell reads as the table's inner lines.
        let first = rows.iter().flat_map(|r| r.cells.iter()).find(|c| !c.covered).map(|c| c.borders);
        if let Some(b) = first {
            let all = Borders::all(b.top);
            if !b.is_empty() && b == all && rows.iter().flat_map(|r| r.cells.iter()).filter(|c| !c.covered).all(|c| c.borders == b) {
                t.inner = b.top;
                if t.borders.is_empty() {
                    t.borders = b;
                }
                for c in rows.iter_mut().flat_map(|r| r.cells.iter_mut()) {
                    c.borders = Borders::default();
                }
            }
        }
        t.rows = rows;
        Some(t)
    }
}

#[derive(Default)]
struct Builder {
    doc: Document,
    open: Vec<Elem>,
    hidden: usize,
    cur: Option<ParaB>,
    /// A collapsible space seen after content, with the format it was seen in.
    pending: Option<Run>,
    /// Just after `<pre>`: one leading newline is dropped.
    pre_start: bool,
    bookmarks: Vec<String>,
    tables: Vec<TableB>,
    /// The styles and lists of a page of Word.
    word: Option<Box<Word>>,
    /// The other parts of a page that is one file.
    files: Vec<Part>,
    /// The next paragraph starts a page.
    page_break: bool,
    /// A section of Word was there.
    section: bool,
    /// The numbers that Word gave the footnotes and endnotes, in their order, and the note that is being read.
    note_ids: [Vec<usize>; 2],
    comments: Vec<(usize, Comment)>,
    /// Comments in the cells of the table that is being read.
    cell_comments: Vec<usize>,
}

const BLOCKS: &[&str] = &[
    "address", "article", "aside", "blockquote", "body", "caption", "center", "dd", "details", "dialog", "dir", "div", "dl", "dt",
    "fieldset", "figcaption", "figure", "footer", "form", "h1", "h2", "h3", "h4", "h5", "h6", "header", "hgroup", "html", "li",
    "listing", "main", "menu", "nav", "ol", "p", "pre", "section", "summary", "table", "tbody", "td", "tfoot", "th", "thead", "tr",
    "ul", "xmp", "plaintext", "legend", "option", "optgroup",
];

/// Elements whose start closes an open `p`.
const CLOSES_P: &[&str] = &[
    "address", "article", "aside", "blockquote", "center", "details", "dialog", "dir", "div", "dl", "fieldset", "figcaption",
    "figure", "footer", "form", "h1", "h2", "h3", "h4", "h5", "h6", "header", "hgroup", "hr", "main", "menu", "nav", "ol", "p",
    "pre", "section", "summary", "table", "ul", "li", "dd", "dt", "listing", "xmp", "plaintext",
];

const HIDDEN: &[&str] = &[
    "head", "script", "style", "template", "svg", "select", "iframe", "object", "canvas", "audio", "video", "textarea", "noembed",
    "noframes", "datalist", "map",
];

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr", "keygen", "basefont",
    "bgsound", "frame", "image",
];

/// Tags that limit how far an end tag (or an implicit close) searches the open elements.
const SCOPE: &[&str] = &["td", "th", "table", "caption", "html", "button", "marquee", "object", "applet", "template"];

fn is_heading(name: &str) -> Option<u8> {
    match name {
        "h1" => Some(1),
        "h2" => Some(2),
        "h3" => Some(3),
        "h4" => Some(4),
        "h5" => Some(5),
        "h6" => Some(6),
        _ => None,
    }
}

impl Builder {
    fn fmt(&self) -> Run {
        self.open.last().map(|e| e.fmt.clone()).unwrap_or_default()
    }

    fn preserve(&self) -> bool {
        self.open.last().is_some_and(|e| e.preserve)
    }

    fn note_kind(&self) -> Option<NoteKind> {
        self.open.iter().rev().find_map(|e| e.notes)
    }

    /// Index of the open element `name`, searching down from the top and stopping at `boundary` elements.
    fn find_open(&self, name: &str, boundary: &[&str]) -> Option<usize> {
        for (i, e) in self.open.iter().enumerate().rev() {
            if e.name == name {
                return Some(i);
            }
            if boundary.contains(&e.name.as_str()) {
                return None;
            }
        }
        None
    }

    /// Closes elements from the top down to and including index `idx`.
    fn pop_to(&mut self, idx: usize) {
        while self.open.len() > idx {
            let block = self.open.last().is_some_and(|e| e.block);
            if block {
                self.flush();
            }
            let Some(e) = self.open.pop() else { break };
            if e.hidden {
                self.hidden = self.hidden.saturating_sub(1);
            }
            self.closed(&e);
        }
    }

    fn close_named(&mut self, name: &str, boundary: &[&str]) {
        if let Some(i) = self.find_open(name, boundary) {
            self.pop_to(i);
        }
    }

    /// Table bookkeeping once an element has been popped.
    fn closed(&mut self, e: &Elem) {
        if let Some((n, from)) = e.quote {
            let text: String = self.cur.iter().flat_map(|p| p.para.runs.iter()).flat_map(|r| r.text.chars()).skip(from).take(500).collect();
            self.comment(n).quote = text.trim().to_string();
        }
        match e.name.as_str() {
            "td" | "th" => {
                if let Some(t) = self.tables.last_mut() {
                    t.end_cell();
                }
            }
            "tr" => {
                if let Some(t) = self.tables.last_mut() {
                    t.end_row();
                }
            }
            "thead" => {
                if let Some(t) = self.tables.last_mut() {
                    t.in_thead = false;
                }
            }
            "table" => {
                if let Some(t) = self.tables.pop() {
                    if let Some(table) = t.build() {
                        self.push_table(table);
                    }
                }
            }
            "pre" => self.pre_start = false,
            _ => {}
        }
    }

    fn start(&mut self, name: &str, attrs: Vec<(String, String)>, self_closing: bool) {
        let attr = |k: &str| attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        // Implicit closes, as browsers do.
        if CLOSES_P.contains(&name) {
            self.close_named("p", SCOPE);
        }
        match name {
            "li" => self.close_named("li", &[SCOPE, &["ul", "ol", "menu", "dir"]].concat()),
            "dt" | "dd" => {
                if let Some(i) = self.open.iter().rposition(|e| e.name == "dt" || e.name == "dd" || e.name == "dl" || SCOPE.contains(&e.name.as_str())) {
                    if matches!(self.open[i].name.as_str(), "dt" | "dd") {
                        self.pop_to(i);
                    }
                }
            }
            "td" | "th" => {
                if let Some(i) = self.open.iter().rposition(|e| matches!(e.name.as_str(), "td" | "th" | "tr" | "table")) {
                    if matches!(self.open[i].name.as_str(), "td" | "th") {
                        self.pop_to(i);
                    }
                }
            }
            "tr" | "thead" | "tbody" | "tfoot" => {
                let stop: &[&str] = if name == "tr" { &["td", "th", "tr", "table"] } else { &["td", "th", "tr", "thead", "tbody", "tfoot", "table"] };
                while let Some(i) = self.open.iter().rposition(|e| stop.contains(&e.name.as_str())) {
                    if self.open[i].name == "table" {
                        break;
                    }
                    self.pop_to(i);
                }
            }
            "option" | "optgroup" => self.close_named("option", SCOPE),
            _ => {}
        }
        if is_heading(name).is_some() && self.open.last().is_some_and(|e| is_heading(&e.name).is_some()) {
            let i = self.open.len() - 1;
            self.pop_to(i);
        }
        if self.hidden == 0 {
            if let Some(l) = attr("lang").or_else(|| attr("xml:lang")).map(sanitize_lang).filter(|l| !l.is_empty()) {
                if matches!(name, "html" | "body") && self.doc.language.is_empty() {
                    self.doc.language = l;
                }
            }
        }

        // Void elements.
        if VOID.contains(&name) {
            if name == "meta" {
                // Usually inside the (hidden) head.
                if attr("name").is_some_and(|n| n.eq_ignore_ascii_case("author")) {
                    if let Some(c) = attr("content") {
                        self.doc.author = c.trim().to_string();
                    }
                }
                return;
            }
            if self.hidden > 0 {
                return;
            }
            match name {
                "br" => {
                    let d = css_decls(attr("style").unwrap_or(""));
                    let breaks = d.iter().any(|(k, v)| matches!(k.as_str(), "page-break-before" | "break-before") && matches!(v.as_str(), "always" | "page" | "left" | "right"));
                    if breaks || self.word.is_some() && mso::get(&d, "mso-break-type") == Some("section-break") {
                        self.flush();
                        self.page_break |= breaks;
                    } else {
                        self.br();
                    }
                }
                "hr" => self.flush(),
                "img" | "image" => self.img(&attrs),
                "col" => {
                    if let Some(t) = self.tables.last_mut() {
                        let span = attr("span").and_then(|s| s.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, 1000);
                        let w = attr("style")
                            .and_then(|s| css_decls(s).into_iter().find(|(k, _)| k == "width").map(|(_, v)| v))
                            .or_else(|| attr("width").map(|s| s.to_string()));
                        let w = w.and_then(|w| {
                            let w = w.trim();
                            if let Some(p) = w.strip_suffix('%') { p.trim().parse::<f32>().ok() } else { css_len(w) }
                        });
                        if t.widths.len() < 1000 {
                            for _ in 0..span {
                                t.widths.push(w.unwrap_or(0.0));
                            }
                        }
                    }
                }
                _ => {}
            }
            return;
        }
        if self.open.len() >= MAX_DEPTH {
            return;
        }

        let parent_fmt = self.fmt();
        let classes: Vec<String> = attr("class").map(|c| c.split_whitespace().map(|s| s.to_ascii_lowercase()).collect()).unwrap_or_default();
        let has_class = |c: &str| classes.iter().any(|x| x == c);
        let style = attr("style").unwrap_or("");
        let mut decls = css_decls(style);
        let block = BLOCKS.contains(&name);
        let mut hidden = HIDDEN.contains(&name) || has_class("backref");
        let of_word = self.word.is_some();
        // Word says "hidden" of the text, which then is hidden text; a browser does not show such a part at all.
        hidden |= !of_word && mso::get(&decls, "display").is_some_and(|d| d.eq_ignore_ascii_case("none"));
        let mut from_word = FromWord::default();
        if let Some(w) = &self.word {
            let mut all = w.of(name, &classes);
            from_word = FromWord::of(name, attr("id").unwrap_or(""), attr("href").unwrap_or(""), &classes, &decls);
            hidden |= from_word.hides || name == "tr" && attr("height") == Some("0");
            all.append(&mut decls);
            decls = all;
        }
        self.word_starts(&from_word, name, &decls);
        let mut preserve = self.preserve() || matches!(name, "pre" | "listing" | "xmp" | "plaintext" | "textarea");
        for (k, v) in &decls {
            if k == "white-space" {
                let v = v.to_ascii_lowercase();
                preserve = v.starts_with("pre") || v == "break-spaces";
            }
        }
        preserve |= from_word.spaces;

        // Character format.
        let mut fmt = parent_fmt.clone();
        fmt.text.clear();
        match name {
            "b" | "strong" => fmt.bold = true,
            "i" | "em" | "cite" | "dfn" | "var" | "address" => fmt.italic = true,
            "ins" | "del" if of_word => {
                fmt.rev = if name == "ins" { 1 } else { 2 };
                let who = attr("cite").unwrap_or("");
                let who = who.strip_prefix("mailto:").unwrap_or(who);
                let (author, date) = (String::from_utf8_lossy(&percent_decode(who)).into_owned(), attr("datetime").unwrap_or("").to_string());
                fmt.by = (!author.is_empty() || !date.is_empty()).then(|| Arc::new(crate::doc::RevBy { author, date }));
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" if of_word => fmt.bold = true,
            "u" | "ins" => fmt.underline = Underline::Single,
            "s" | "strike" | "del" => fmt.strike = true,
            "sup" => fmt.vert = 1,
            "sub" => fmt.vert = 2,
            "code" | "tt" | "kbd" | "samp" => fmt.font = Some("monospace".into()),
            "mark" => fmt.highlight = 0xFFFF_FF00,
            "font" => {
                if let Some(c) = attr("color").and_then(css_colour) {
                    fmt.color = c;
                }
                if let Some(f) = attr("face").and_then(|f| f.split(',').next()).map(|f| f.trim().trim_matches(|c| c == '\'' || c == '"').to_string()) {
                    if !f.is_empty() {
                        fmt.font = Some(f);
                    }
                }
                if let Some(s) = attr("size").and_then(|s| s.trim().parse::<i32>().ok()) {
                    fmt.size = [7.5, 10.0, 12.0, 13.5, 18.0, 24.0, 36.0][(s.clamp(1, 7) - 1) as usize];
                }
            }
            "a" => {
                if let Some(h) = attr("href") {
                    fmt.link = safe_href(h.trim());
                }
            }
            _ => {}
        }
        if !decls.is_empty() {
            apply_css(&mut fmt, &decls, name, block);
        }

        let mut props = None;
        if block && !matches!(name, "html" | "body" | "table" | "tbody" | "thead" | "tfoot" | "tr" | "ul" | "ol" | "dl" | "menu" | "dir") {
            let mut p = BlockProps::default();
            if let Some(a) = attr("align").and_then(align_word) {
                p.align = Some(a);
            }
            if name == "center" {
                p.align = Some(1);
            }
            if of_word && has_class("msotitle") || has_class("title") {
                p.style = Some(ParaStyle::Title);
            } else if of_word && has_class("msosubtitle") || has_class("subtitle") {
                p.style = Some(ParaStyle::Subtitle);
            } else if let Some(c) = classes.iter().find_map(|c| c.strip_prefix("style-")) {
                // Class names were lower-cased above; read the original spelling back from the attribute.
                let orig = attr("class").unwrap_or("").split_whitespace().find(|x| x.to_ascii_lowercase() == format!("style-{c}")).unwrap_or("");
                p.style = Some(ParaStyle::Custom(orig.get(6..).unwrap_or(c).to_string()));
            }
            if of_word && (has_class("msoquote") || has_class("msointensequote")) {
                p.style = Some(ParaStyle::Quote);
            }
            p.equation = has_class("equation");
            if name == "dd" {
                p.indent = 36.0;
            }
            let cell = matches!(name, "td" | "th");
            for (k, v) in &decls {
                match k.as_str() {
                    "text-align" => p.align = align_word(v).or(p.align),
                    _ if cell => {}
                    "margin-left" => p.indent = css_len(v).unwrap_or(p.indent),
                    "margin-right" => p.right_indent = css_len(v).unwrap_or(p.right_indent),
                    "text-indent" => p.first_line = css_len(v).unwrap_or(p.first_line),
                    "margin-top" => p.before = css_len(v).or(p.before),
                    "margin-bottom" => p.after = css_len(v).or(p.after),
                    "margin" => {
                        let vals: Vec<Option<f32>> = v.split_whitespace().map(css_len).collect();
                        let (t, r, b, l) = match vals.len() {
                            1 => (vals[0], vals[0], vals[0], vals[0]),
                            2 => (vals[0], vals[1], vals[0], vals[1]),
                            3 => (vals[0], vals[1], vals[2], vals[1]),
                            4 => (vals[0], vals[1], vals[2], vals[3]),
                            _ => (None, None, None, None),
                        };
                        p.before = t.or(p.before);
                        p.after = b.or(p.after);
                        p.right_indent = r.unwrap_or(p.right_indent);
                        p.indent = l.unwrap_or(p.indent);
                    }
                    "line-height" => {
                        let v = v.trim();
                        p.line = if let Some(pc) = v.strip_suffix('%') {
                            pc.trim().parse::<f32>().ok().map(|x| x / 100.0)
                        } else if let Ok(x) = v.parse::<f32>() {
                            Some(x)
                        } else {
                            p.line
                        };
                    }
                    "border-style" if v.eq_ignore_ascii_case("none") => p.borders = Borders::default(),
                    "page-break-before" | "break-before" => p.page_break = matches!(v.trim(), "always" | "page" | "left" | "right"),
                    "background-color" | "background" => p.shading = css_background(v).unwrap_or(p.shading),
                    "border" => p.borders = Borders::all(css_border(v)),
                    "border-top" => p.borders.top = css_border(v),
                    "border-bottom" => p.borders.bottom = css_border(v),
                    "border-left" => p.borders.left = css_border(v),
                    "border-right" => p.borders.right = css_border(v),
                    _ => {}
                }
            }
            if of_word && !cell {
                p.word = Some(word_props(&mut p, &decls, from_word.list.take(), classes.iter().any(|c| c.starts_with("msolist")), name == "li"));
            }
            props = Some(Box::new(p));
        }
        let notes = if from_word.note.is_some() {
            from_word.note
        } else if has_class("footnotes") {
            Some(NoteKind::Foot)
        } else if has_class("endnotes") {
            Some(NoteKind::End)
        } else {
            None
        };

        if block {
            self.flush();
        }
        if hidden {
            self.hidden += 1;
        }
        let in_hidden = self.hidden > 0;
        let quote = from_word.quote.map(|n| (n, self.cur.as_ref().map_or(0, |p| p.para.runs.iter().map(|r| r.text.chars().count()).sum::<usize>() + usize::from(self.pending.is_some()))));
        self.open.push(Elem { name: name.to_string(), fmt, hidden, preserve, block, props, notes, mark: from_word.mark, spaces: from_word.spaces, quote });

        if !in_hidden {
            self.started(name, &attrs, &decls, &classes);
        }
        if self_closing {
            let i = self.open.len() - 1;
            self.pop_to(i);
        }
    }

    /// Work done when an element opens (tables, links, notes).
    fn started(&mut self, name: &str, attrs: &[(String, String)], decls: &[(String, String)], classes: &[String]) {
        let attr = |k: &str| attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        match name {
            "table" => {
                let mut t = TableB::default();
                for (k, v) in decls {
                    match k.as_str() {
                        "border" => t.borders = Borders::all(css_border(v)),
                        "border-top" => t.borders.top = css_border(v),
                        "border-bottom" => t.borders.bottom = css_border(v),
                        "border-left" => t.borders.left = css_border(v),
                        "border-right" => t.borders.right = css_border(v),
                        _ => {}
                    }
                }
                if self.word.is_some() {
                    mso::true_widths(decls, &mut t.borders);
                    t.padding = mso::get(decls, "mso-padding-alt").and_then(mso::padding).map_or(0.0, |p| p[1]);
                }
                if t.borders.is_empty() && attr("border").and_then(|b| b.trim().parse::<f32>().ok()).is_some_and(|b| b > 0.0) {
                    t.borders = Borders::all(BorderLine { width: 0.75, color: 0xFF00_0000, style: 0 });
                }
                self.tables.push(t);
            }
            "thead" => {
                if let Some(t) = self.tables.last_mut() {
                    t.in_thead = true;
                }
            }
            "tbody" | "tfoot" => {
                if let Some(t) = self.tables.last_mut() {
                    t.in_thead = false;
                }
            }
            "tr" => {
                if let Some(t) = self.tables.last_mut() {
                    t.end_row();
                    if t.asked.len() < 1000 {
                        t.asked.push(Vec::new());
                    }
                    let height = decls.iter().find(|(k, _)| k == "height").and_then(|(_, v)| css_len(v)).unwrap_or(0.0);
                    t.row = Some(RowB { cells: vec![], header: t.in_thead, height });
                }
            }
            "td" | "th" => {
                if let Some(t) = self.tables.last_mut() {
                    t.end_cell();
                    if t.row.is_none() {
                        t.row = Some(RowB { cells: vec![], header: t.in_thead, height: 0.0 });
                    }
                    let span = |k: &str, max: u32| attr(k).and_then(|s| s.trim().parse::<u32>().ok()).map(|v| v.min(max)).unwrap_or(1);
                    let mut c = CellB { rs: span("rowspan", 65534), cs: span("colspan", 1000).max(1), th: name == "th", ..Default::default() };
                    if let Some(v) = attr("valign") {
                        c.v_align = match v.trim().to_ascii_lowercase().as_str() { "middle" | "center" => 1, "bottom" => 2, _ => 0 };
                    }
                    if let Some(bg) = attr("bgcolor").and_then(css_colour) {
                        c.shading = bg;
                    }
                    if let Some(r) = t.asked.last_mut().filter(|r| r.len() < 1000) {
                        let w = mso::get(decls, "width").or(attr("width")).and_then(css_len).unwrap_or(0.0);
                        r.push((w, c.cs));
                    }
                    for (k, v) in decls {
                        match k.as_str() {
                            "background-color" | "background" => c.shading = css_background(v).unwrap_or(c.shading),
                            "vertical-align" => c.v_align = match v.trim() { "middle" | "center" => 1, "bottom" => 2, _ => 0 },
                            "border" => c.borders = Borders::all(css_border(v)),
                            "border-top" => c.borders.top = css_border(v),
                            "border-bottom" => c.borders.bottom = css_border(v),
                            "border-left" => c.borders.left = css_border(v),
                            "border-right" => c.borders.right = css_border(v),
                            _ => {}
                        }
                    }
                    if self.word.is_some() {
                        mso::true_widths(decls, &mut c.borders);
                    }
                    t.cell = Some(c);
                }
            }
            "a" => {
                let href = attr("href").unwrap_or("").trim();
                if self.word.is_some() && self.word_note_mark(href) {
                    return;
                }
                if let Some(n) = href.strip_prefix("#fn").and_then(|d| d.parse::<usize>().ok()).filter(|n| (1..=100_000).contains(n)) {
                    // A note mark: written back as superscript digits; the visible number inside is skipped.
                    let mut f = self.fmt();
                    f.vert = 0;
                    f.link = None;
                    self.append(&note_mark(n), &f);
                    if let Some(e) = self.open.last_mut() {
                        e.hidden = true;
                    }
                    self.hidden += 1;
                    return;
                }
                if attr("href").is_none() {
                    // Comments and notes of Word have names of their own.
                    let own = |id: &str| self.word.is_some() && ["_msocom_", "_msoanchor_", "_ftn", "_edn"].iter().any(|p| id.starts_with(p));
                    if let Some(id) = attr("id").or_else(|| attr("name")).map(str::trim).filter(|s| !s.is_empty()) {
                        if id.len() <= 200 && !own(id) {
                            self.bookmark(id.to_string());
                        }
                    }
                }
            }
            "pre" | "listing" => self.pre_start = true,
            "span" if classes.iter().any(|c| c == "tab") => {
                let f = self.fmt();
                self.append("\t", &f);
                if let Some(e) = self.open.last_mut() {
                    e.hidden = true;
                }
                self.hidden += 1;
            }
            _ => {}
        }
    }

    fn end(&mut self, name: &str) {
        if name == "br" {
            if self.hidden == 0 {
                self.br();
            }
            return;
        }
        let boundary: &[&str] = match name {
            "td" | "th" | "tr" | "thead" | "tbody" | "tfoot" | "caption" => &["table"],
            "table" => &[],
            "li" => &["ul", "ol", "td", "th", "table", "caption"],
            _ => SCOPE,
        };
        if let Some(i) = self.find_open(name, boundary) {
            self.pop_to(i);
        }
    }

    fn title(&mut self, t: &str) {
        if self.doc.title.is_empty() {
            self.doc.title = t.split_whitespace().collect::<Vec<_>>().join(" ");
        }
    }

    fn bookmark(&mut self, name: String) {
        match self.cur.as_mut() {
            Some(p) => p.para.bookmarks.push(name),
            None => self.bookmarks.push(name),
        }
    }

    /// The paragraph text goes into, created from the open elements when needed.
    fn ensure_para(&mut self) -> &mut ParaB {
        if self.cur.is_none() {
            let mut style = ParaStyle::Body;
            let mut numbered = false;
            let mut depth = 0usize;
            let mut level = 0usize;
            let mut align = None;
            let mut equation = false;
            let mut props: Option<&BlockProps> = None;
            // Lines around some paragraphs stand in a part around them.
            let mut frame: Option<&BlockProps> = None;
            for e in &self.open {
                match e.name.as_str() {
                    "ul" | "menu" | "dir" => {
                        depth += 1;
                        numbered = false;
                    }
                    "ol" => {
                        depth += 1;
                        numbered = true;
                    }
                    "li" => {
                        style = if numbered { ParaStyle::Number } else { ParaStyle::Bullet };
                        level = depth.saturating_sub(1).min(8);
                    }
                    "blockquote" => style = ParaStyle::Quote,
                    "pre" | "listing" | "xmp" | "plaintext" => style = ParaStyle::Code,
                    n => {
                        if let Some(l) = is_heading(n) {
                            style = ParaStyle::Heading(l);
                        }
                    }
                }
                if let Some(p) = e.props.as_deref() {
                    if let Some(s) = &p.style {
                        style = s.clone();
                    }
                    if p.align.is_some() {
                        align = p.align;
                    }
                    equation |= p.equation;
                    if e.name == "div" && p.word.is_some() && !p.borders.is_empty() {
                        frame = Some(p);
                    }
                    props = Some(p);
                }
            }
            let mut para = Paragraph { style, level: level as u8, align: align.unwrap_or(0), ..Default::default() };
            if let Some(p) = props {
                para.indent = p.indent;
                para.right_indent = p.right_indent;
                para.first_line = p.first_line;
                para.before = p.before;
                para.after = p.after;
                para.line = p.line;
                para.page_break_before = p.page_break;
                para.borders = p.borders;
                para.shading = p.shading;
            }
            let word = props.and_then(|p| p.word.as_deref()).cloned().map(|mut w| {
                let (b, space) = match frame {
                    Some(f) if para.borders.is_empty() => (f.borders, f.word.as_ref().map_or([0.0; 4], |w| w.padding)),
                    _ => (para.borders, w.padding),
                };
                w.geo.rules = mso::rules(&b, space);
                w.geo.shade = (para.shading != 0).then_some(para.shading as i32);
                w
            });
            para.bookmarks = std::mem::take(&mut self.bookmarks);
            para.page_break_before |= std::mem::take(&mut self.page_break);
            self.cur = Some(ParaB { para, equation, word, ..Default::default() });
        }
        self.cur.get_or_insert_with(ParaB::default)
    }

    /// Adds text with a format, merging with the last run when the format is the same.
    fn append(&mut self, text: &str, fmt: &Run) {
        if text.is_empty() {
            return;
        }
        let p = self.ensure_para();
        p.line_start = text.ends_with('\n');
        match p.para.runs.last_mut() {
            Some(last) if last.same_format(fmt) => last.text.push_str(text),
            _ => p.para.runs.push(Run { text: text.to_string(), ..fmt.clone() }),
        }
    }

    fn text(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        let mut fmt = self.fmt();
        // Letters of a font with signs show as these signs.
        let signs;
        let mut s = s;
        if let Some(f) = fmt.font.as_deref().filter(|f| crate::symbols::is_symbol_font(f)) {
            signs = crate::symbols::text(f, s);
            s = &signs;
            fmt.font = self.open.iter().rev().find_map(|e| e.fmt.font.clone().filter(|f| !crate::symbols::is_symbol_font(f)));
        }
        if self.hidden > 0 {
            if self.open.iter().any(|e| e.mark) && self.cur.as_ref().is_none_or(|p| p.mark.len() < 200) {
                self.ensure_para().mark.push_str(s);
            }
            return;
        }
        let plain;
        if self.open.last().is_some_and(|e| e.spaces) {
            plain = s.replace('\u{A0}', " ");
            s = &plain;
        }
        if self.preserve() {
            let mut s = s;
            if std::mem::take(&mut self.pre_start) {
                s = s.strip_prefix('\n').unwrap_or(s);
            }
            let clean: String = s.chars().filter(|&c| xml_char(c) && c != '\r').collect();
            if let Some(f) = self.pending.take() {
                self.append(" ", &f);
            }
            self.append(&clean, &fmt);
            return;
        }
        self.pre_start = false;
        let mut buf = String::new();
        for c in s.chars() {
            if matches!(c, ' ' | '\t' | '\n' | '\x0c') {
                let started = self.cur.as_ref().is_some_and(|p| !p.para.runs.is_empty() && !p.line_start) || !buf.is_empty();
                if started && self.pending.is_none() {
                    if !buf.is_empty() {
                        self.append(&buf, &fmt);
                        buf.clear();
                    }
                    self.pending = Some(fmt.clone());
                }
                continue;
            }
            if !xml_char(c) {
                continue;
            }
            if let Some(f) = self.pending.take() {
                if f.same_format(&fmt) {
                    buf.push(' ');
                } else {
                    self.append(" ", &f);
                }
            }
            buf.push(c);
        }
        if !buf.is_empty() {
            self.append(&buf, &fmt);
        }
    }

    fn br(&mut self) {
        self.pending = None;
        let fmt = self.fmt();
        self.append("\n", &fmt);
        if let Some(p) = self.cur.as_mut() {
            p.explicit = true;
            p.line_start = true;
        }
    }

    fn img(&mut self, attrs: &[(String, String)]) {
        let attr = |k: &str| attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        let Some(src) = attr("src").map(str::trim) else { return };
        let (bytes, mime) = if let Some(rest) = src.get(..5).filter(|p| p.eq_ignore_ascii_case("data:")).map(|_| &src[5..]) {
            let Some((meta, data)) = rest.split_once(',') else { return };
            let meta_l = meta.to_ascii_lowercase();
            let bytes = if meta_l.ends_with(";base64") { base64_decode(data) } else { Some(percent_decode(data)) };
            (bytes, meta_l.split(';').next().unwrap_or("").trim().to_string())
        } else {
            let Some(p) = self.file(src) else { return };
            (Some(p.data.clone()), p.kind.split(';').next().unwrap_or("").trim().to_string())
        };
        let Some(bytes) = bytes.filter(|b| !b.is_empty()) else { return };
        let ext = match mime.as_str() {
            "image/png" => "png",
            "image/jpeg" | "image/jpg" | "image/pjpeg" => "jpeg",
            "image/gif" => "gif",
            "image/svg+xml" => "svg",
            "image/webp" => "webp",
            "image/bmp" => "bmp",
            m => m.strip_prefix("image/").unwrap_or(""),
        }
        .to_string();
        let mut im = Image { bytes, ext, alt: attr("alt").unwrap_or("").to_string(), ..Default::default() };
        if im.ext.is_empty() {
            if let Some((e, _)) = image_type(&im) {
                im.ext = if e == "jpg" { "jpeg".into() } else { e.into() };
            }
        }
        let px = |k: &str| attr(k).and_then(|v| v.trim().trim_end_matches("px").parse::<f32>().ok()).filter(|v| *v > 0.0 && *v < 1e6);
        im.width_px = px("width").unwrap_or(0.0) as u32;
        im.height_px = px("height").unwrap_or(0.0) as u32;
        for (k, v) in css_decls(attr("style").unwrap_or("")) {
            let v = v.trim();
            match k.as_str() {
                "width" => {
                    if let Some(p) = v.strip_suffix('%').and_then(|p| p.trim().parse::<f32>().ok()) {
                        im.frac = (p / 100.0).clamp(0.0, 1.0);
                    }
                }
                "transform" => {
                    if let Some(d) = v.strip_prefix("rotate(").and_then(|r| r.strip_suffix("deg)")).and_then(|d| d.trim().parse::<f32>().ok()) {
                        im.rotation = d;
                    }
                }
                _ => {}
            }
        }
        self.flush();
        if self.note_kind().is_none() && self.tables.iter().all(|t| t.cell.is_none()) {
            self.doc.blocks.push(Block::Image(im));
        }
    }

    /// The part of the same file that an address points to.
    fn file(&self, address: &str) -> Option<&Part> {
        if self.files.is_empty() {
            return None;
        }
        let a = String::from_utf8_lossy(&percent_decode(address)).into_owned();
        if let Some(id) = a.get(..4).filter(|c| c.eq_ignore_ascii_case("cid:")).map(|_| &a[4..]) {
            return self.files.iter().find(|p| p.id.eq_ignore_ascii_case(id));
        }
        let same = |p: &&Part| p.place.eq_ignore_ascii_case(&a);
        self.files.iter().find(same).or_else(|| self.files.iter().find(|p| !p.place.is_empty() && String::from_utf8_lossy(&percent_decode(&mht::last(&p.place))) == mht::last(&a)))
    }

    /// Ends the current paragraph and sends it where it belongs (document, table cell or notes).
    fn flush(&mut self) {
        self.pending = None;
        let Some(mut pb) = self.cur.take() else { return };
        // A final line break is not shown by browsers.
        if let Some(last) = pb.para.runs.last_mut() {
            if pb.para.style != ParaStyle::Code && last.text.ends_with('\n') {
                last.text.pop();
            }
        }
        pb.para.runs.retain(|r| !r.text.is_empty());
        if self.word.is_some() {
            self.finish_word(&mut pb);
        }
        if pb.para.runs.is_empty() && !pb.explicit {
            if !pb.para.bookmarks.is_empty() {
                self.bookmarks.append(&mut pb.para.bookmarks);
            }
            self.page_break |= pb.para.page_break_before;
            return;
        }
        if !pb.comments.is_empty() {
            self.place_comments(std::mem::take(&mut pb.comments));
        }
        if pb.equation {
            let text = pb.para.text();
            if self.note_kind().is_none() && self.tables.iter().all(|t| t.cell.is_none()) {
                self.doc.blocks.push(Block::Equation(text));
                return;
            }
        }
        if pb.para.style == ParaStyle::Code && pb.para.runs.iter().any(|r| r.text.contains('\n')) {
            let mut lines = split_lines(std::mem::take(&mut pb.para.runs));
            if lines.len() > 1 && lines.last().is_some_and(|l| l.is_empty()) {
                lines.pop();
            }
            let template = pb.para;
            for (k, runs) in lines.into_iter().enumerate() {
                let mut p = Paragraph { runs, ..template.clone() };
                if k > 0 {
                    p.bookmarks.clear();
                }
                self.push_para(p);
            }
            return;
        }
        self.push_para(pb.para);
    }

    fn push_para(&mut self, p: Paragraph) {
        if let Some(kind) = self.note_kind() {
            let t = p.text();
            match kind {
                NoteKind::Foot => self.doc.footnotes.push(t),
                NoteKind::End => self.doc.endnotes.push(t),
                NoteKind::WordFoot(n) | NoteKind::WordEnd(n) => {
                    let end = matches!(kind, NoteKind::WordEnd(_));
                    let k = self.note_index(n, end);
                    let notes = if end { &mut self.doc.endnotes } else { &mut self.doc.footnotes };
                    if notes.len() <= k {
                        notes.resize(k + 1, String::new());
                    }
                    add_line(&mut notes[k], t.trim_matches([' ', '\u{A0}']));
                }
                NoteKind::Comment(n) => add_line(&mut self.comment(n).text, t.trim_matches([' ', '\u{A0}'])),
            }
            return;
        }
        for t in self.tables.iter_mut().rev() {
            if let Some(c) = t.cell.as_mut() {
                c.paras.push(p);
                return;
            }
        }
        self.doc.blocks.push(Block::Para(p));
    }

    /// A finished table: into the document, or (nested in a cell) flattened into that cell's paragraphs.
    fn push_table(&mut self, table: Table) {
        let in_cell = self.tables.iter().any(|t| t.cell.is_some());
        if in_cell || self.note_kind().is_some() {
            for c in table.rows.into_iter().flat_map(|r| r.cells.into_iter()) {
                for p in c.paras {
                    self.push_para(p);
                }
            }
        } else {
            let here = self.doc.blocks.len() as u32;
            for n in std::mem::take(&mut self.cell_comments) {
                self.comment(n).anchor = here;
            }
            self.doc.blocks.push(Block::Table(table));
        }
    }

    fn finish(mut self) -> Document {
        self.pop_to(0);
        self.flush();
        while let Some(t) = self.tables.pop() {
            if let Some(table) = t.build() {
                self.push_table(table);
            }
        }
        for n in 0..2 {
            let notes = if n == 0 { &mut self.doc.footnotes } else { &mut self.doc.endnotes };
            if notes.len() < self.note_ids[n].len() {
                notes.resize(self.note_ids[n].len(), String::new());
            }
        }
        self.doc.comments.extend(self.comments.into_iter().map(|c| c.1).filter(|c| !c.text.is_empty()));
        if self.word.is_some() {
            mso::lift(&mut self.doc);
        }
        self.doc
    }
}

fn add_line(to: &mut String, line: &str) {
    if !to.is_empty() {
        to.push('\n');
    }
    to.push_str(line);
}

/// What a tag of Word is beside what its name says.
#[derive(Debug, Default)]
struct FromWord {
    hides: bool,
    mark: bool,
    spaces: bool,
    tabs: usize,
    list: Option<mso::ListRef>,
    note: Option<NoteKind>,
    /// The comment that stands here, or whose text it is.
    at_comment: Option<usize>,
    quote: Option<usize>,
    author: Option<(String, String)>,
}

/// "ftn3" with the lead "ftn" is 3.
fn numbered(v: &str, lead: &str) -> Option<usize> {
    v.strip_prefix(lead)?.parse().ok().filter(|n| (1..=100_000).contains(n))
}

impl FromWord {
    fn of(name: &str, id: &str, href: &str, classes: &[String], d: &[(String, String)]) -> FromWord {
        let mut f = FromWord::default();
        let class = |c: &str| classes.iter().any(|x| x == c);
        for (k, v) in d {
            match k.as_str() {
                "mso-list" if v.eq_ignore_ascii_case("ignore") => (f.mark, f.hides) = (true, true),
                "mso-list" => f.list = mso::list_ref(v),
                "mso-tab-count" if name == "span" => f.tabs = v.split_whitespace().next().and_then(|n| n.parse().ok()).unwrap_or(1).min(50),
                "mso-spacerun" => f.spaces = v == "yes",
                "mso-special-character" => f.hides |= v == "comment",
                "mso-comment-reference" => f.quote = v.rsplit('_').next().and_then(|n| n.trim().parse().ok()),
                "mso-comment-author" => f.author.get_or_insert_default().0 = css_text(v),
                "mso-comment-date" => f.author.get_or_insert_default().1 = v.trim().to_string(),
                _ => {}
            }
        }
        f.hides |= f.tabs > 0 || class("msocomoff");
        if name == "div" {
            f.note = numbered(id, "ftn").map(NoteKind::WordFoot).or(numbered(id, "edn").map(NoteKind::WordEnd)).or(numbered(id, "_com_").map(NoteKind::Comment));
        }
        if class("msocomanchor") {
            f.hides = true;
            f.at_comment = numbered(href, "#_msocom_");
        }
        f.at_comment = f.at_comment.or(f.quote);
        f
    }
}

/// What the styles of Word say of the place of a paragraph.
fn word_props(p: &mut BlockProps, d: &[(String, String)], list: Option<mso::ListRef>, list_class: bool, item: bool) -> Box<WordProps> {
    let mut w = WordProps { list, list_class, ..Default::default() };
    let round = |v: f32| (v * 100.0).round() / 100.0;
    for (k, v) in d {
        match k.as_str() {
            // The place of a list tag comes from the list.
            "margin" | "margin-left" if !item => w.left = Some(round(p.indent)),
            "text-indent" if !item => w.first = Some(round(p.first_line)),
            "margin-right" => w.geo.right = Some(round(p.right_indent)),
            "tab-stops" => w.geo.stops = mso::stops(v),
            "line-height" => w.geo.line = mso::line(v, mso::get(d, "mso-line-height-rule") == Some("exactly")),
            "mso-add-space" => w.geo.tight = Some(v == "auto"),
            "padding" => w.padding = mso::padding(v).unwrap_or_default(),
            _ => {}
        }
    }
    if item {
        (p.indent, p.first_line) = (0.0, 0.0);
    }
    if mso::get(d, "line-height").is_some_and(|v| v.trim() == "normal") {
        p.line = Some(1.0);
    }
    // The space that Word finds itself, as a browser has it for a paragraph.
    for (k, v, name) in [(0, &mut p.before, "mso-margin-top-alt"), (1, &mut p.after, "mso-margin-bottom-alt")] {
        if mso::get(d, name) == Some("auto") {
            *v = Some(14.0);
            w.geo.auto[k] = Some(true);
        }
        *v = v.map(round);
    }
    (p.indent, p.right_indent, p.first_line) = (round(p.indent), round(p.right_indent), round(p.first_line));
    mso::true_widths(d, &mut p.borders);
    Box::new(w)
}

impl Builder {
    /// What a tag of Word does before its text is read.
    fn word_starts(&mut self, f: &FromWord, name: &str, decls: &[(String, String)]) {
        if self.hidden > 0 || self.word.is_none() {
            return;
        }
        if f.tabs > 0 {
            let fmt = self.fmt();
            if let Some(p) = self.pending.take() {
                self.append(" ", &p);
            }
            self.append(&"\t".repeat(f.tabs), &fmt);
        }
        if let Some(n) = f.at_comment {
            self.comment(n);
            let p = self.ensure_para();
            if !p.comments.contains(&n) {
                p.comments.push(n);
            }
        }
        if let Some((author, date)) = &f.author {
            if let Some(NoteKind::Comment(n)) = self.note_kind() {
                let c = self.comment(n);
                c.author = author.clone();
                if !date.is_empty() {
                    c.date = comment_date(date);
                }
            }
        }
        if let Some(n) = f.quote {
            if let Some(d) = mso::get(decls, "mso-comment-date") {
                self.comment(n).date = comment_date(d);
            }
        }
        if name != "div" {
            return;
        }
        let Some((page, heads)) = mso::get(decls, "page").and_then(|n| self.word.as_ref()?.page(n)) else { return };
        if !self.section {
            self.section = true;
            self.flush();
            self.doc.page = page;
            self.heads(heads);
        } else if std::mem::take(&mut self.page_break) {
            self.flush();
            self.doc.blocks.push(Block::Section(page));
        }
    }

    /// The headers and footers of the first section, which are in another part of the file.
    fn heads(&mut self, heads: Vec<(&'static str, String, String)>) {
        for (kind, file, id) in heads {
            let Some(text) = self.file(&file).map(page_text).and_then(|t| head_text(&t, &id)) else { continue };
            match kind {
                "mso-header" => self.doc.header.default = text,
                "mso-footer" => self.doc.footer.default = text,
                "mso-first-header" => self.doc.header.first = Some(text),
                _ => self.doc.footer.first = Some(text),
            }
        }
    }

    fn comment(&mut self, n: usize) -> &mut Comment {
        let k = self.comments.iter().position(|c| c.0 == n).unwrap_or_else(|| {
            self.comments.push((n, Comment { anchor: u32::MAX, ..Default::default() }));
            self.comments.len() - 1
        });
        &mut self.comments[k].1
    }

    fn place_comments(&mut self, of: Vec<usize>) {
        if self.tables.iter().any(|t| t.cell.is_some()) {
            self.cell_comments.extend(of);
            return;
        }
        let here = self.doc.blocks.len() as u32;
        for n in of {
            self.comment(n).anchor = here;
        }
    }

    /// The place of a note of Word among the notes of its kind.
    fn note_index(&mut self, n: usize, end: bool) -> usize {
        let ids = &mut self.note_ids[usize::from(end)];
        ids.iter().position(|i| *i == n).unwrap_or_else(|| {
            ids.push(n);
            ids.len() - 1
        })
    }

    /// The mark of a note of Word in the text, and the mark before the note itself. True: the link is one.
    fn word_note_mark(&mut self, href: &str) -> bool {
        let back = numbered(href, "#_ftnref").or(numbered(href, "#_ednref")).is_some();
        let mark = match (numbered(href, "#_ftn"), numbered(href, "#_edn")) {
            (Some(n), _) => note_mark(self.note_index(n, false) + 1),
            (_, Some(n)) => crate::doc::endnotes::sup(self.note_index(n, true) + 1),
            _ if back => String::new(),
            _ => return false,
        };
        if !back {
            let mut f = self.fmt();
            (f.vert, f.link) = (0, None);
            let before = self.cur.as_ref().and_then(|p| p.para.runs.last()).and_then(|r| r.text.chars().last());
            self.append(&crate::doc::notes::beside(before, mark), &f);
        }
        if let Some(e) = self.open.last_mut() {
            e.hidden = true;
        }
        self.hidden += 1;
        true
    }

    /// Makes a list item of a paragraph with the mark of one, and gives a paragraph its place.
    fn finish_word(&mut self, pb: &mut ParaB) {
        // Word puts a hard space into an empty paragraph.
        if !pb.para.runs.is_empty() && pb.para.runs.iter().all(|r| r.text.trim_matches('\u{A0}').is_empty()) {
            pb.para.runs.clear();
            pb.explicit = true;
        }
        let Some(w) = pb.word.take() else { return };
        let place = (w.left.unwrap_or(0.0), w.first.unwrap_or(0.0));
        let heading = matches!(pb.para.style, ParaStyle::Heading(_) | ParaStyle::Title | ParaStyle::Subtitle);
        let mut geo = w.geo;
        let mut item = None;
        let Some(word) = self.word.as_mut() else { return };
        if let Some(r) = w.list.as_ref().filter(|_| !pb.para.runs.is_empty() || pb.explicit || !pb.mark.is_empty()) {
            item = word.item(r, &pb.mark, heading, place).map(|i| (i, r.level));
        } else if w.list_class && !matches!(pb.para.style, ParaStyle::Bullet | ParaStyle::Number) {
            let text = pb.para.text();
            if let Some((mark, len)) = mso::leading_mark(&text) {
                // The list is as deep as its indent says.
                let level = ((place.0 / 36.0).round() as i32 - 1).clamp(0, 8) as usize;
                item = word.item_by_mark("", level, mark, heading, place).map(|i| (i, level));
                if item.is_some() {
                    cut_start(&mut pb.para.runs, len);
                }
            }
        }
        if let Some((i, level)) = item {
            if heading {
                geo.numbered = level as u8 + 1;
            } else {
                pb.para.style = if i.bullet { ParaStyle::Bullet } else { ParaStyle::Number };
                pb.para.level = level as u8;
            }
            pb.para.start = i.number;
            geo.list = Some(i.shape);
            pb.explicit = true;
        }
        if w.left.is_some() && (place.0 != 0.0 || geo.list.is_some()) {
            geo.left = w.left;
        }
        if w.first.is_some() && (place.1 != 0.0 || geo.list.is_some()) {
            geo.first = w.first;
        }
        pb.para.geo = geo.packed();
    }
}

/// Takes the first `n` bytes of the text away.
fn cut_start(runs: &mut Vec<Run>, mut n: usize) {
    for r in runs.iter_mut() {
        let k = n.min(r.text.len());
        r.text.drain(..k);
        n -= k;
    }
    runs.retain(|r| !r.text.is_empty());
}

/// "20270102T1030" as the other readers give a date.
fn comment_date(v: &str) -> String {
    let d: Vec<char> = v.chars().filter(char::is_ascii_digit).collect();
    if d.len() < 12 {
        return String::new();
    }
    let s = |r: std::ops::Range<usize>| d[r].iter().collect::<String>();
    format!("{}-{}-{}T{}:{}:00", s(0..4), s(4..6), s(6..8), s(8..10), s(10..12))
}

/// The text of a header or footer with the name `id`, with its page numbers as fields and its parts at the left, in the middle and at the right.
fn head_text(src: &str, id: &str) -> Option<String> {
    let at = [format!("id={id}"), format!("id=\"{id}\""), format!("id='{id}'")]
        .iter()
        .find_map(|n| src.match_indices(n.as_str()).find(|(i, m)| !src[i + m.len()..].starts_with(|c: char| c.is_ascii_alphanumeric())).map(|x| x.0))?;
    let from = src[..at].rfind('<')?;
    let low = src[from..].to_ascii_lowercase();
    let (mut i, mut deep) = (0, 0);
    let end = loop {
        let (open, close) = (low[i..].find("<div"), low[i..].find("</div"));
        match (open, close) {
            (Some(o), Some(c)) if o < c => (i, deep) = (i + o + 4, deep + 1),
            (_, Some(c)) => {
                (i, deep) = (i + c + 5, deep - 1);
                if deep <= 0 {
                    break i - 5;
                }
            }
            _ => break low.len(),
        }
    };
    // The fields are in remarks: the code in one, then the text that it gave, then a remark that ends it.
    let mut page = String::new();
    let mut rest = &src[from..from + end];
    while let Some(i) = rest.find("<!--[if supportFields]>") {
        page += &rest[..i];
        let stop = rest[i..].find("<![endif]-->").map_or(rest.len(), |k| i + k + 12);
        let mut words = Words::default();
        tokenize(&rest[i + 23..stop.max(i + 23)].replace("<![endif]-->", ""), &mut words);
        rest = &rest[stop..];
        let field = match words.0.split_whitespace().next().unwrap_or_default() {
            "PAGE" => crate::doc::notes::PAGE,
            "NUMPAGES" | "SECTIONPAGES" => crate::doc::notes::PAGES,
            _ => continue,
        };
        page += field;
        let Some(k) = rest.find("<!--[if supportFields]>") else { continue };
        rest = &rest[k..];
    }
    page += rest;
    let d = from_html(&format!("<p class=MsoNormal></p>{page}</div>"));
    let lines: Vec<String> = d
        .blocks
        .iter()
        .filter_map(|b| if let Block::Para(p) = b { Some((p.text(), p.align)) } else { None })
        .filter(|(t, _)| !t.trim().is_empty())
        .map(|(t, align)| match align {
            _ if t.contains('\t') => t,
            1 => t,
            2 => format!("\t{t}"),
            _ => format!("{t}\t"),
        })
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// Only the text of a piece of HTML.
#[derive(Default)]
pub(crate) struct Words(pub String);

impl Reader for Words {
    fn start(&mut self, _: &str, _: Vec<(String, String)>, _: bool) {}
    fn end(&mut self, _: &str) {}
    fn text(&mut self, t: &str) {
        self.0 += t;
    }
}

/// Character formatting from CSS declarations. `block` elements put their background on the paragraph, not the text.
fn apply_css(fmt: &mut Run, decls: &[(String, String)], name: &str, block: bool) {
    let mut deco_style: Option<&str> = None;
    let mut line_through_here = false;
    for (k, v) in decls {
        let lv = v.to_ascii_lowercase();
        match k.as_str() {
            "color" => {
                if let Some(c) = css_colour(v) {
                    fmt.color = c;
                }
            }
            "font-weight" => {
                fmt.bold = match lv.trim() {
                    "bold" | "bolder" => true,
                    "normal" | "lighter" => false,
                    n => n.parse::<u32>().map(|w| w >= 600).unwrap_or(fmt.bold),
                }
            }
            "font-style" => fmt.italic = lv.contains("italic") || lv.contains("oblique"),
            "text-decoration" | "text-decoration-line" => {
                if lv.contains("none") {
                    fmt.underline = Underline::None;
                    fmt.strike = false;
                    fmt.double_strike = false;
                }
                if lv.contains("underline") && fmt.underline == Underline::None {
                    fmt.underline = Underline::Single;
                }
                if lv.contains("line-through") {
                    fmt.strike = true;
                    line_through_here = true;
                }
                for s in ["double", "dotted", "dashed", "wavy"] {
                    if lv.split_whitespace().any(|w| w == s) {
                        deco_style = Some(s);
                    }
                }
            }
            "text-decoration-style" => {
                deco_style = ["double", "dotted", "dashed", "wavy"].into_iter().find(|s| lv.trim() == *s);
            }
            "background-color" | "background" if !block => {
                if let Some(c) = css_background(&lv) {
                    fmt.highlight = c;
                }
            }
            "font-size" => {
                let t = lv.trim();
                let size = if let Some(p) = t.strip_suffix('%') {
                    p.trim().parse::<f32>().ok().map(|p| p / 100.0 * if fmt.size > 0.0 { fmt.size } else { 12.0 })
                } else {
                    match t {
                        "xx-small" => Some(7.0),
                        "x-small" => Some(7.5),
                        "small" => Some(10.0),
                        "medium" => Some(12.0),
                        "large" => Some(13.5),
                        "x-large" => Some(18.0),
                        "xx-large" => Some(24.0),
                        _ if t.ends_with("em") => t.trim_end_matches("rem").trim_end_matches("em").trim().parse::<f32>().ok().map(|e| e * if fmt.size > 0.0 && !t.ends_with("rem") { fmt.size } else { 12.0 }),
                        _ => css_len(t),
                    }
                };
                if let Some(s) = size.filter(|s| *s > 0.0 && *s < 2000.0) {
                    fmt.size = (s * 100.0).round() / 100.0;
                }
            }
            "font" => {
                // "7.0pt Times New Roman", "italic bold 12pt/14pt Arial, sans-serif"
                let at = v.split_whitespace().position(|w| css_len(w.split('/').next().unwrap_or_default()).is_some_and(|n| n > 0.0));
                if let Some(at) = at {
                    let words: Vec<&str> = v.split_whitespace().collect();
                    fmt.bold = words[..at].iter().any(|w| matches!(w.to_ascii_lowercase().as_str(), "bold" | "bolder" | "600" | "700" | "800" | "900"));
                    fmt.italic = words[..at].iter().any(|w| matches!(w.to_ascii_lowercase().as_str(), "italic" | "oblique"));
                    if let Some(z) = css_len(words[at].split('/').next().unwrap_or_default()).filter(|z| *z < 2000.0) {
                        fmt.size = (z * 100.0).round() / 100.0;
                    }
                    let name = words[at + 1..].join(" ");
                    let name = name.split(',').next().unwrap_or_default().trim_matches([' ', '\'', '"']);
                    if !name.is_empty() {
                        fmt.font = Some(name.to_string());
                    }
                }
            }
            "mso-hide" => fmt.hidden = lv.trim() == "all",
            "text-underline" if fmt.underline != Underline::None => {
                fmt.underline = match lv.trim() {
                    "double" => Underline::Double,
                    "words" => Underline::Words,
                    s if s.contains("wav") => Underline::Wavy,
                    s if s.starts_with("dotted") => Underline::Dotted,
                    s if s.contains("dash") => Underline::Dashed,
                    s if s.contains("thick") => Underline::Thick,
                    _ => Underline::Single,
                };
            }
            "font-family" => {
                let first = v.split(',').next().unwrap_or("").trim().trim_matches(|c| c == '\'' || c == '"').trim();
                if !first.is_empty() {
                    fmt.font = Some(first.to_string());
                }
            }
            "font-variant" | "font-variant-caps" => fmt.small_caps = lv.contains("small-caps"),
            "text-transform" => fmt.all_caps = lv.trim() == "uppercase",
            "letter-spacing" => {
                fmt.spacing = if lv.trim() == "normal" { 0.0 } else { css_len(&lv).unwrap_or(fmt.spacing) };
            }
            "vertical-align" if !matches!(name, "td" | "th") => match lv.trim() {
                "super" => fmt.vert = 1,
                "sub" => fmt.vert = 2,
                "baseline" => fmt.vert = 0,
                _ => {}
            },
            _ => {}
        }
    }
    if let Some(s) = deco_style {
        let strike_el = matches!(name, "s" | "strike" | "del");
        if strike_el || (line_through_here && fmt.underline == Underline::None) {
            if s == "double" {
                fmt.double_strike = true;
                fmt.strike = false;
            }
        } else if fmt.underline != Underline::None {
            fmt.underline = match s {
                "double" => Underline::Double,
                "dotted" => Underline::Dotted,
                "dashed" => Underline::Dashed,
                _ => Underline::Wavy,
            };
        }
    }
}

/// `%xx` escapes of a non-base64 `data:` URI.
pub(crate) fn percent_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// Splits runs at line breaks into lines of runs.
fn split_lines(runs: Vec<Run>) -> Vec<Vec<Run>> {
    let mut lines: Vec<Vec<Run>> = vec![Vec::new()];
    for r in runs {
        for (k, part) in r.text.split('\n').enumerate() {
            if k > 0 {
                lines.push(Vec::new());
            }
            if !part.is_empty() {
                if let Some(line) = lines.last_mut() {
                    line.push(Run { text: part.to_string(), ..r.clone() });
                }
            }
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trip() {
        for n in 0..40 {
            let data: Vec<u8> = (0..n).map(|i| (i * 37 + 11) as u8).collect();
            assert_eq!(base64_decode(&base64_encode(&data)).unwrap(), data);
        }
        assert_eq!(base64_encode(b"Man"), "TWFu");
        assert_eq!(base64_encode(b"Ma"), "TWE=");
        assert_eq!(base64_decode("TW E=\n").unwrap(), b"Ma");
        assert!(base64_decode("TW*E").is_none());
    }

    #[test]
    fn notes_split() {
        assert_eq!(split_notes("a¹b²³", 30), vec![("a", 0), ("¹", 1), ("b", 0), ("²³", 23)]);
        assert_eq!(split_notes("x²", 1), vec![("x²", 0)]);
        assert_eq!(note_mark(12), "¹²");
    }

    #[test]
    fn entities() {
        assert_eq!(decode_entities("a&amp;b &lt;&#65;&#x42;&eacute;&nbsp;&bogus; & &copy"), "a&b <ABé\u{A0}&bogus; & ©");
        assert_eq!(decode_entities("&#150;"), "–");
    }
}
