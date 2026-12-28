//! Tiny DOM on top of quick-xml: element names keep their prefix ("a:t", "r:id"), like the Kotlin `Node`.

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

#[derive(Debug, Clone, Default)]
pub struct Node {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
    /// Text directly inside this element (not including children).
    pub text: String,
    /// Text runs and children in document order (for mixed content such as ODF paragraphs).
    pub order: Vec<Item>,
}

/// One piece of an element's content, in document order.
#[derive(Debug, Clone)]
pub enum Item {
    Text(String),
    /// Index into `children`.
    Child(usize),
}

impl Node {
    fn push_child(&mut self, n: Node) {
        self.children.push(n);
        self.order.push(Item::Child(self.children.len() - 1));
    }

    fn push_text(&mut self, t: &str) {
        self.text.push_str(t);
        match self.order.last_mut() {
            Some(Item::Text(prev)) => prev.push_str(t),
            _ => self.order.push(Item::Text(t.to_string())),
        }
    }
}

impl Node {
    pub fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }

    pub fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }

    /// Direct children with this name.
    pub fn kids<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }

    /// Every descendant whose name matches ignoring any namespace prefix ("c:chart" and "chart" both match "chart").
    pub fn all_local<'a>(&'a self, name: &str) -> Vec<&'a Node> {
        let mut out = Vec::new();
        fn walk<'a>(n: &'a Node, name: &str, out: &mut Vec<&'a Node>) {
            for c in &n.children {
                if c.name.rsplit(':').next() == Some(name) {
                    out.push(c);
                }
                walk(c, name, out);
            }
        }
        walk(self, name, &mut out);
        out
    }

    /// Attribute value ignoring the prefix ("r:id" and "id" both match "id").
    pub fn attr_local(&self, k: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| n.rsplit(':').next() == Some(k)).map(|(_, v)| v.as_str())
    }

    /// Every descendant with this name, in document order.
    pub fn all<'a>(&'a self, name: &str) -> Vec<&'a Node> {
        let mut out = Vec::new();
        fn walk<'a>(n: &'a Node, name: &str, out: &mut Vec<&'a Node>) {
            for c in &n.children {
                if c.name == name {
                    out.push(c);
                }
                walk(c, name, out);
            }
        }
        walk(self, name, &mut out);
        out
    }
}

/// Text as it stands in a paragraph of an OpenDocument file, where a reader makes one space of all white space: tabs and line
/// ends are elements, and so are spaces after a space and at the start of a paragraph. `after_space` goes on from one piece of
/// the paragraph to the next, and is true at its start.
pub fn odf_text(t: &str, after_space: &mut bool) -> String {
    let mut out = String::with_capacity(t.len());
    let mut more = 0usize;
    let mut plain = String::new();
    for c in t.chars().chain(std::iter::once('\0')) {
        if c == ' ' && *after_space {
            more += 1;
            continue;
        }
        if more > 0 {
            out.push_str(&esc(&plain));
            plain.clear();
            out.push_str(&if more > 1 { format!("<text:s text:c=\"{more}\"/>") } else { "<text:s/>".into() });
            more = 0;
            *after_space = false;
        }
        match c {
            '\0' => break,
            '\t' | '\n' => {
                out.push_str(&esc(&plain));
                plain.clear();
                out.push_str(if c == '\t' { "<text:tab/>" } else { "<text:line-break/>" });
                *after_space = false;
            }
            c => {
                plain.push(c);
                *after_space = c == ' ';
            }
        }
    }
    out.push_str(&esc(&plain));
    out
}

/// The same for a paragraph of its own.
pub fn odf_line(t: &str) -> String {
    odf_text(t, &mut true)
}

/// White space in the paragraphs of an OpenDocument file: line ends and tabs are spaces, more than one of them is one, and at
/// the start of a paragraph there is none. A file that a program wrote with one element on a line has them.
pub fn odf_spaces(n: &mut Node) {
    fn text(n: &mut Node, after_space: &mut bool) {
        let mut changed = false;
        for item in &mut n.order {
            match item {
                Item::Text(t) => {
                    let plain = !t.contains(['\n', '\t', '\r']) && !t.contains("  ") && !(*after_space && t.starts_with(' '));
                    if !plain {
                        let mut out = String::with_capacity(t.len());
                        for c in t.chars() {
                            let white = matches!(c, ' ' | '\n' | '\t' | '\r');
                            if !(white && *after_space) {
                                out.push(if white { ' ' } else { c });
                            }
                            *after_space = white;
                        }
                        *t = out;
                        changed = true;
                    } else if !t.is_empty() {
                        *after_space = t.ends_with(' ');
                    }
                }
                Item::Child(i) => {
                    let Some(c) = n.children.get_mut(*i) else { continue };
                    match c.name.as_str() {
                        // These have paragraphs of their own, or are no text.
                        "office:annotation" | "text:ruby-text" | "svg:title" | "svg:desc" => odf_spaces(c),
                        // A space after a picture or a note is not the second one after the space before it.
                        name if name == "text:note" || name.starts_with("draw:") => {
                            odf_spaces(c);
                            *after_space = false;
                        }
                        "text:s" | "text:tab" | "text:line-break" => *after_space = false,
                        _ => text(c, after_space),
                    }
                }
            }
        }
        if changed {
            n.text = n.order.iter().filter_map(|i| if let Item::Text(t) = i { Some(t.as_str()) } else { None }).collect();
        }
    }
    if matches!(n.name.as_str(), "text:p" | "text:h") {
        text(n, &mut true);
    } else {
        n.children.iter_mut().for_each(odf_spaces);
    }
}

fn element(e: &BytesStart) -> Node {
    let mut n = Node { name: e.name().as_ref().to_string(), ..Default::default() };
    for a in e.attributes().flatten() {
        let key = a.key.as_ref().to_string();
        let val = a.normalized_value(quick_xml::XmlVersion::Implicit1_0).map(|v| v.into_owned()).unwrap_or_default();
        n.attrs.push((key, val));
    }
    n
}

/// Parses a document and returns its root element.
/// XML written in UTF-16 (a byte-order mark, or "<" with a zero byte beside it), or declared in another
/// code page and not valid UTF-8, as UTF-8, which the parser reads. The XML standard allows these and the old Kotlin readers opened them;
/// None for UTF-8 text.
fn to_utf8(bytes: &[u8]) -> Option<Vec<u8>> {
    let (le, body) = match bytes {
        [0xFF, 0xFE, rest @ ..] => (true, rest),
        [0xFE, 0xFF, rest @ ..] => (false, rest),
        [b'<', 0, ..] => (true, bytes),
        [0, b'<', ..] => (false, bytes),
        _ => {
            let head = String::from_utf8_lossy(&bytes[..bytes.len().min(200)]).to_ascii_lowercase();
            let decl = head.split("?>").next().unwrap_or("").split("encoding").nth(1).unwrap_or("");
            let label: String = decl.trim_start_matches([' ', '=', '"', '\'']).chars().take_while(|c| !matches!(c, '"' | '\'' | ' ')).collect();
            let coded = encoding_rs::Encoding::for_label(label.as_bytes()).filter(|e| *e != encoding_rs::UTF_8);
            // Japanese text can have only the letters of plain text.
            if coded != Some(encoding_rs::ISO_2022_JP) && std::str::from_utf8(bytes).is_ok() {
                return None;
            }
            let coded = coded?;
            if coded != encoding_rs::WINDOWS_1252 {
                return Some(coded.decode_without_bom_handling(bytes).0.into_owned().into_bytes());
            }
            return Some(bytes.iter().map(|b| crate::office_logic::cp1252(*b)).collect::<String>().into_bytes());
        }
    };
    let units = body.chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) });
    let text: String = char::decode_utf16(units).map(|c| c.unwrap_or('\u{FFFD}')).collect();
    // The declaration still names UTF-16; the parser reads the bytes as they are, which are now UTF-8.
    Some(text.replacen("encoding=\"UTF-16\"", "encoding=\"UTF-8\"", 1).replacen("encoding='UTF-16'", "encoding='UTF-8'", 1).into_bytes())
}

/// The deepest element nesting that the tree keeps. Real documents nest about 60 levels (tables in tables, text boxes in
/// drawings). Deeper elements are kept one beside the other at this level, so their text stays but the tree, and every reader
/// that walks it, stays shallow: a file nested 200,000 levels deep used up the stack and stopped the app.
pub const MAX_DEPTH: usize = 256;

pub fn parse(bytes: &[u8]) -> Result<Node, String> {
    parse_with(bytes, false)
}

/// Like [parse], but a part that is cut short or damaged keeps what was read before the damage: the elements still
/// open are closed at that point. For readers that show what they can of a damaged file (slides). Err only when no
/// element was read at all.
pub fn parse_lenient(bytes: &[u8]) -> Result<Node, String> {
    parse_marked(bytes).map(|(n, _)| n)
}

/// [parse_lenient], and whether the part was damaged (for the main part of a document, so the app can say so). A whole
/// part is read strictly. A damaged one is read again with these repairs: a lone `&` is text, an end tag with the wrong name
/// closes the open element of that name (or nothing, when none is open), and a second top element goes into the first.
pub fn parse_marked(bytes: &[u8]) -> Result<(Node, bool), String> {
    match parse_with(bytes, false) {
        Ok(n) => Ok((n, false)),
        Err(e) => parse_with(&escape_lone_amps(bytes), true).map(|n| (n, true)).map_err(|_| e),
    }
}

/// `&` that does not start an entity or character reference, as `&amp;` (a common fault of hand-made XML).
fn escape_lone_amps(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len() + 16);
    for (i, &c) in b.iter().enumerate() {
        if c == b'&' {
            let rest = &b[i + 1..b.len().min(i + 12)];
            let ok = rest.iter().position(|&x| x == b';').is_some_and(|e| {
                let name = &rest[..e];
                !name.is_empty() && (name[0] == b'#' || name[0].is_ascii_alphabetic()) && name.iter().all(|x| x.is_ascii_alphanumeric() || *x == b'#')
            });
            if !ok {
                out.extend_from_slice(b"&amp;");
                continue;
            }
        }
        out.push(c);
    }
    out
}

/// A character XML 1.0 allows in text (a saved file with any other is refused by Office).
fn xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..)
}

fn parse_with(bytes: &[u8], lenient: bool) -> Result<Node, String> {
    let wide = to_utf8(bytes);
    let bytes = wide.as_deref().unwrap_or(bytes);
    let mut reader = Reader::from_reader(bytes);
    if lenient {
        // A wrong end tag is handled below instead of ending the read.
        reader.config_mut().check_end_names = false;
    }
    let mut stack: Vec<Node> = Vec::new();
    let mut root: Option<Node> = None;
    let mut buf = Vec::new();
    // End tags still to come for elements that were closed early at MAX_DEPTH.
    let mut early = 0usize;
    // Closes the elements still open (a lenient read that stopped early).
    fn close(stack: &mut Vec<Node>, root: &mut Option<Node>) {
        while let Some(n) = stack.pop() {
            match stack.last_mut() {
                Some(p) => p.push_child(n),
                None => *root = Some(n),
            }
        }
    }
    loop {
        let ev = match reader.read_event_into(&mut buf) {
            Ok(ev) => ev,
            Err(e) => {
                if lenient && (root.is_some() || !stack.is_empty()) {
                    if root.is_none() {
                        close(&mut stack, &mut root);
                    }
                    break;
                }
                return Err(format!("XML error: {e}"));
            }
        };
        match ev {
            Event::Start(e) => {
                if stack.len() >= MAX_DEPTH {
                    if let Some(n) = stack.pop() {
                        match stack.last_mut() {
                            Some(p) => p.push_child(n),
                            None => root = Some(n),
                        }
                    }
                    early += 1;
                }
                stack.push(element(&e));
            }
            Event::Empty(e) => {
                let n = element(&e);
                match stack.last_mut() {
                    Some(p) => p.push_child(n),
                    None => root = Some(n),
                }
            }
            Event::End(e) => {
                if early > 0 {
                    early -= 1;
                } else if lenient && stack.last().is_some_and(|t| t.name.as_str() != e.name().into_inner()) {
                    // A wrong end tag in a damaged part closes the open element of that name and those inside it, or
                    // nothing when no open element has that name.
                    if let Some(at) = stack.iter().rposition(|t| t.name.as_str() == e.name().into_inner()) {
                        while stack.len() > at {
                            let Some(n) = stack.pop() else { break };
                            match stack.last_mut() {
                                Some(p) => p.push_child(n),
                                None => root = Some(n),
                            }
                        }
                    }
                } else {
                    match stack.pop() {
                        Some(n) => match (stack.last_mut(), root.as_mut()) {
                            (Some(p), _) => p.push_child(n),
                            // A second top element in a damaged part goes into the first, so neither is lost.
                            (None, Some(r)) if lenient => r.push_child(n),
                            (None, _) => root = Some(n),
                        },
                        // An end tag with nothing open: in a damaged part, the rest after the root.
                        None if lenient => break,
                        None => return Err("unbalanced XML".into()),
                    }
                }
            }
            Event::Text(t) => {
                if let Some(p) = stack.last_mut() {
                    p.push_text(&t.xml10_content());
                }
            }
            // Since quick-xml 0.38, `&amp;` and `&#38;` arrive as their own events.
            Event::GeneralRef(r) => {
                if let Some(p) = stack.last_mut() {
                    // A reference to a character that XML does not allow (&#1;, &#xD800;) is shown as U+FFFD instead of
                    // failing the whole part, as Office does.
                    match r.resolve_char_ref() {
                        Ok(Some(c)) if !xml_char(c) => p.push_text("\u{FFFD}"),
                        Ok(Some(c)) => p.push_text(c.encode_utf8(&mut [0u8; 4])),
                        Ok(None) => match quick_xml::escape::resolve_predefined_entity(&r) {
                            Some(s) => p.push_text(s),
                            None => p.push_text(&format!("&{};", &*r)),
                        },
                        Err(_) => p.push_text("\u{FFFD}"),
                    }
                }
            }
            Event::CData(t) => {
                if let Some(p) = stack.last_mut() {
                    p.push_text(&t.xml10_content());
                }
            }
            Event::Eof => {
                if lenient && root.is_none() {
                    close(&mut stack, &mut root);
                }
                break;
            }
            _ => {}
        }
        buf.clear();
    }
    root.ok_or_else(|| "empty XML document".to_string())
}

impl Node {
    /// A new element with attributes (name, value) in order.
    pub fn new(name: &str, attrs: &[(&str, &str)]) -> Node {
        Node { name: name.into(), attrs: attrs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), ..Default::default() }
    }

    /// Sets an attribute (keeping its place when it exists), or removes it when `v` is None.
    pub fn set_attr(&mut self, k: &str, v: Option<&str>) {
        match (self.attrs.iter_mut().find(|(n, _)| n == k), v) {
            (Some(slot), Some(v)) => slot.1 = v.into(),
            (Some(_), None) => self.attrs.retain(|(n, _)| n != k),
            (None, Some(v)) => self.attrs.push((k.into(), v.into())),
            (None, None) => {}
        }
    }

    /// The first direct child with this name, mutably.
    pub fn child_mut(&mut self, name: &str) -> Option<&mut Node> {
        self.children.iter_mut().find(|c| c.name == name)
    }

    /// The first direct child with this name, appended as an empty element when there is none.
    pub fn child_or_add(&mut self, name: &str) -> &mut Node {
        let i = match self.children.iter().position(|c| c.name == name) {
            Some(i) => i,
            None => {
                self.add(Node::new(name, &[]));
                self.children.len() - 1
            }
        };
        &mut self.children[i]
    }

    /// The first direct child with this name, inserted as an empty element at `at` (clamped) when there is none.
    pub fn child_or_insert(&mut self, at: usize, name: &str) -> &mut Node {
        let i = match self.children.iter().position(|c| c.name == name) {
            Some(i) => i,
            None => {
                let i = at.min(self.children.len());
                self.insert(i, Node::new(name, &[]));
                i
            }
        };
        &mut self.children[i]
    }

    /// Appends a child, keeping the mixed-content order in step.
    /// Puts what `mc:AlternateContent` holds for all programs in its place, here and in the elements below.
    pub(crate) fn settle(&mut self) {
        if self.children.iter().any(|c| c.name.ends_with(":AlternateContent")) {
            let old = std::mem::take(&mut self.children);
            let mut at = Vec::with_capacity(old.len());
            for c in old {
                let from = self.children.len();
                if c.name.ends_with(":AlternateContent") {
                    self.children.extend(c.children.into_iter().find(|f| f.name.ends_with(":Fallback")).map(|f| f.children).unwrap_or_default());
                } else {
                    self.children.push(c);
                }
                at.push(from..self.children.len());
            }
            self.order = std::mem::take(&mut self.order).into_iter().flat_map(|i| match i {
                Item::Child(k) => at.get(k).cloned().unwrap_or_default().map(Item::Child).collect(),
                t => vec![t],
            }).collect();
        }
        self.children.iter_mut().for_each(Node::settle);
    }

    pub fn add(&mut self, n: Node) {
        self.push_child(n);
    }

    /// Inserts a child at `i` (clamped), keeping the mixed-content order in step.
    pub fn insert(&mut self, i: usize, n: Node) {
        let i = i.min(self.children.len());
        self.children.insert(i, n);
        // Rebuild the order: text runs keep their places relative to the old children.
        let mut order = Vec::with_capacity(self.order.len() + 1);
        let mut done = false;
        for item in self.order.drain(..) {
            match item {
                Item::Child(c) if c >= i => {
                    if !done {
                        order.push(Item::Child(i));
                        done = true;
                    }
                    order.push(Item::Child(c + 1));
                }
                other => order.push(other),
            }
        }
        if !done {
            order.push(Item::Child(i));
        }
        self.order = order;
    }

    /// Removes the children for which `f` is true, keeping the mixed-content order in step.
    pub fn retain_children(&mut self, mut f: impl FnMut(&Node) -> bool) {
        let mut map = vec![usize::MAX; self.children.len()];
        let mut kept = Vec::new();
        for (i, c) in self.children.drain(..).enumerate() {
            if f(&c) {
                map[i] = kept.len();
                kept.push(c);
            }
        }
        self.children = kept;
        self.order.retain_mut(|item| match item {
            Item::Child(c) => {
                if map[*c] == usize::MAX {
                    false
                } else {
                    *c = map[*c];
                    true
                }
            }
            Item::Text(_) => true,
        });
    }

    /// Serialises like the Kotlin `Node.toXml`: attributes in order, direct text (when not blank, or when there are no
    /// children) before the children. Faithful for the OOXML parts, whose text lives in leaf elements.
    pub fn to_xml(&self, out: &mut String) {
        out.push('<');
        out.push_str(&self.name);
        for (k, v) in &self.attrs {
            out.push(' ');
            out.push_str(k);
            out.push_str("=\"");
            out.push_str(&esc(v));
            out.push('"');
        }
        if self.children.is_empty() && self.text.is_empty() {
            out.push_str("/>");
        } else {
            out.push('>');
            if self.children.is_empty() || !self.text.trim().is_empty() {
                out.push_str(&esc(&self.text).replace("&quot;", "\""));
            }
            for c in &self.children {
                c.to_xml(out);
            }
            out.push_str("</");
            out.push_str(&self.name);
            out.push('>');
        }
    }

    /// Serialises keeping mixed content in document order (the Kotlin `toMixedXml` over `#text` children): text runs
    /// and children interleaved as parsed. New children added with [`Node::add`] come after existing text.
    pub fn to_mixed_xml(&self, out: &mut String) {
        out.push('<');
        out.push_str(&self.name);
        for (k, v) in &self.attrs {
            out.push(' ');
            out.push_str(k);
            out.push_str("=\"");
            out.push_str(&esc(v));
            out.push('"');
        }
        if self.children.is_empty() && self.text.is_empty() {
            out.push_str("/>");
            return;
        }
        out.push('>');
        if self.order.is_empty() {
            out.push_str(&esc(&self.text).replace("&quot;", "\""));
            for c in &self.children {
                c.to_mixed_xml(out);
            }
        } else {
            for item in &self.order {
                match item {
                    Item::Text(t) => out.push_str(&esc(t).replace("&quot;", "\"")),
                    Item::Child(i) => {
                        if let Some(c) = self.children.get(*i) {
                            c.to_mixed_xml(out);
                        }
                    }
                }
            }
        }
        out.push_str("</");
        out.push_str(&self.name);
        out.push('>');
    }
}

/// Escapes text for XML content and attribute values. A character that XML 1.0 does not allow (U+0001 to U+001F but tab and
/// line ends, U+FFFE, U+FFFF) is left out: a text with one, from a damaged file or pasted text, made a saved file that Word
/// and LibreOffice refuse to open.
pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c if !xml_char(c) => {}
            c => o.push(c),
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_prefixes_text_and_entities() {
        let n = parse(br#"<?xml version="1.0"?><a:r xmlns:a="x"><a:t k="1&amp;2">hi &lt;you&gt;</a:t><b/><a:t>!</a:t></a:r>"#).unwrap();
        assert_eq!(n.name, "a:r");
        let ts = n.all("a:t");
        assert_eq!(ts.len(), 2);
        assert_eq!(ts[0].text, "hi <you>");
        assert_eq!(ts[0].attr("k"), Some("1&2"));
        assert!(n.child("b").is_some());
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse(b"not xml at all").is_err());
        assert!(parse(b"<a><b></a>").is_err());
    }
}

#[cfg(test)]
mod encoding_tests {
    use super::*;

    /// XML in UTF-16 or Windows-1252 (allowed by the standard) opened in the old Kotlin reader; the Rust parser failed on it.
    #[test]
    fn utf16_and_windows_1252_xml_are_read() {
        let xml = "<?xml version=\"1.0\" encoding=\"UTF-16\"?><a><b>wide é 😀</b></a>";
        let be: Vec<u8> = [0xFEu8, 0xFF].into_iter().chain(xml.encode_utf16().flat_map(|u| u.to_be_bytes())).collect();
        let le: Vec<u8> = xml.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        for b in [be, le] {
            let n = parse(&b).unwrap();
            assert_eq!(n.child("b").unwrap().text, "wide é 😀");
        }
        assert!(to_utf8(b"<a/>").is_none());
        // Windows-1252, as the declaration says.
        let cp: &[u8] = b"<?xml version=\"1.0\" encoding=\"windows-1252\"?><a><b>\x80 caf\xe9</b></a>";
        assert_eq!(parse(cp).unwrap().child("b").unwrap().text, "\u{20AC} caf\u{e9}");
    }
}

#[cfg(test)]
mod depth_tests {
    use super::*;

    fn depth(n: &Node) -> usize {
        1 + n.children.iter().map(depth).max().unwrap_or(0)
    }

    /// A file nested 200,000 levels deep used up the stack and stopped the app; the tree now stays at MAX_DEPTH and the text stays.
    #[test]
    fn very_deep_nesting_is_kept_shallow_with_its_text() {
        let n = 200_000;
        let xml = format!("<r>{}<t>deep</t>{}<t>after</t></r>", "<x>".repeat(n), "</x>".repeat(n));
        let root = parse(xml.as_bytes()).unwrap();
        assert!(depth(&root) <= MAX_DEPTH + 1);
        let texts: Vec<&str> = root.all("t").iter().map(|t| t.text.as_str()).collect();
        assert_eq!(texts, ["deep", "after"]);
        // Siblings that close at the limit stay in order, and the document still parses as balanced.
        let xml = format!("<r>{}<a>1</a><b>2</b>{}</r>", "<x>".repeat(MAX_DEPTH), "</x>".repeat(MAX_DEPTH));
        let root = parse(xml.as_bytes()).unwrap();
        let ab: Vec<&str> = root.all_local("a").into_iter().chain(root.all_local("b")).map(|n| n.text.as_str()).collect();
        assert_eq!(ab, ["1", "2"]);
    }
}

#[cfg(test)]
mod hostile_tests {
    use super::*;

    /// A reference to a character that XML does not allow failed the whole part (a slide disappeared).
    #[test]
    fn bad_character_reference_becomes_a_replacement_mark() {
        let n = parse(b"<a><t>x&#x1;y&#xD800;z</t></a>").unwrap();
        assert_eq!(n.child("t").unwrap().text, "x\u{FFFD}y\u{FFFD}z");
    }

    /// A part cut short keeps what came before the cut in the lenient read; the strict read still refuses it.
    #[test]
    fn lenient_read_keeps_a_truncated_part() {
        let cut = b"<sld><tree><sp><t>one</t></sp><sp><t>tw";
        assert!(parse(cut).is_err());
        let n = parse_lenient(cut).unwrap();
        let ts = n.all("t");
        assert_eq!(ts[0].text, "one");
        assert_eq!(ts.len(), 2);
        // Damage in the middle: everything before it.
        let bad = b"<sld><t>ok</t><t>bad</x></sld>";
        assert!(parse(bad).is_err());
        assert_eq!(parse_lenient(bad).unwrap().all("t")[0].text, "ok");
        assert!(parse_lenient(b"not xml").is_err());
        assert!(parse_lenient(b"").is_err());
    }
}

#[cfg(test)]
mod marked_tests {
    use super::*;

    fn texts(n: &Node) -> Vec<String> {
        n.all("t").iter().map(|t| t.text.clone()).collect()
    }

    #[test]
    fn a_damaged_part_keeps_what_was_read() {
        // Cut short.
        let (n, bad) = parse_marked(b"<d><p><t>one</t></p><p><t>two</t></p><p><t>thr").unwrap();
        assert!(bad);
        assert_eq!(texts(&n), ["one", "two", "thr"]);
        // A lone & and a wrong end tag in the middle.
        let (n, bad) = parse_marked(b"<d><p><t>a & b</t></p><p><t>x</r></t></p><p><t>after</t></p></d>").unwrap();
        assert!(bad);
        assert_eq!(texts(&n), ["a & b", "x", "after"]);
        // A whole part is not damaged, and garbage stays an error.
        assert!(!parse_marked(b"<d><t>ok</t></d>").unwrap().1);
        assert!(parse_marked(b"\x01\x02 not xml").is_err());
        assert!(parse_marked(b"").is_err());
        // The strict parser still refuses them.
        assert!(parse(b"<d><p><t>a & b</t></p></d>").is_err());
    }
}

/// Renames elements and attributes whose namespace is in `map` (namespace URI, the prefix the readers look for; "" for none)
/// to that prefix. The readers match names with their usual prefix ("w:p"), but XML lets a file use any prefix, or none:
/// a .docx written as `<ns0:document xmlns:ns0="…/main">` or `<document xmlns="…/main">` opened as an empty document.
/// Names are changed only where the file's prefix differs, so a usual file is left as it is.
pub fn canon_prefixes(root: &mut Node, map: &[(&str, &str)]) {
    // Fast check: every declaration in the file already uses the usual prefix.
    fn decls_ok(n: &Node, map: &[(&str, &str)], depth: usize) -> bool {
        if depth > MAX_DEPTH + 2 {
            return true;
        }
        n.attrs.iter().all(|(k, v)| {
            let p = if k == "xmlns" { Some("") } else { k.strip_prefix("xmlns:") };
            match p {
                Some(p) => map.iter().find(|(u, _)| u == v).map_or(true, |(_, want)| *want == p),
                None => true,
            }
        }) && n.children.iter().all(|c| decls_ok(c, map, depth + 1))
    }
    if decls_ok(root, map, 0) {
        return;
    }
    fn walk(n: &mut Node, scope: &mut Vec<(String, String)>, map: &[(&str, &str)], depth: usize) {
        if depth > MAX_DEPTH + 2 {
            return;
        }
        let mark = scope.len();
        for (k, v) in &n.attrs {
            if k == "xmlns" {
                scope.push((String::new(), v.clone()));
            } else if let Some(p) = k.strip_prefix("xmlns:") {
                scope.push((p.to_string(), v.clone()));
            }
        }
        let rename = |name: &str, attr: bool, scope: &[(String, String)]| -> Option<String> {
            let (prefix, local) = match name.split_once(':') {
                Some((p, l)) => (p, l),
                // An attribute with no prefix has no namespace.
                None if attr => return None,
                None => ("", name),
            };
            if prefix == "xmlns" || name == "xmlns" || prefix == "xml" {
                return None;
            }
            let uri = scope.iter().rev().find(|(p, _)| p == prefix)?.1.as_str();
            let (_, want) = map.iter().find(|(u, _)| *u == uri)?;
            if *want == prefix {
                return None;
            }
            Some(if want.is_empty() { local.to_string() } else { format!("{want}:{local}") })
        };
        if let Some(nn) = rename(&n.name, false, scope) {
            n.name = nn;
        }
        for (k, _) in n.attrs.iter_mut() {
            if let Some(nk) = rename(k, true, scope) {
                *k = nk;
            }
        }
        for c in n.children.iter_mut() {
            walk(c, scope, map, depth + 1);
        }
        scope.truncate(mark);
    }
    walk(root, &mut Vec::new(), map, 0);
}

#[cfg(test)]
mod prefix_tests {
    use super::*;

    #[test]
    fn other_prefixes_and_the_default_namespace_get_the_usual_prefix() {
        let map = [("urn:w", "w"), ("urn:r", "r")];
        let mut n = parse(br#"<ns0:document xmlns:ns0="urn:w" xmlns:x="urn:r"><ns0:p x:id="1"><ns0:t>a</ns0:t></ns0:p></ns0:document>"#).unwrap();
        canon_prefixes(&mut n, &map);
        assert_eq!(n.name, "w:document");
        assert_eq!(n.all("w:t")[0].text, "a");
        assert_eq!(n.all("w:p")[0].attr("r:id"), Some("1"));
        let mut n = parse(br#"<document xmlns="urn:w"><p><t>b</t></p><o xmlns="urn:other"/></document>"#).unwrap();
        canon_prefixes(&mut n, &map);
        assert_eq!(n.all("w:t")[0].text, "b");
        assert!(n.child("o").is_some(), "another namespace stays");
        let mut n = parse(br#"<w:document xmlns:w="urn:w"><w:p/></w:document>"#).unwrap();
        canon_prefixes(&mut n, &map);
        assert!(n.child("w:p").is_some());
    }
}

#[cfg(test)]
mod esc_tests {
    use super::*;

    #[test]
    fn opendocument_text_keeps_its_white_space() {
        assert_eq!(odf_line("  a  b\tc d "), "<text:s text:c=\"2\"/>a <text:s/>b<text:tab/>c d ");
        let mut after = false;
        assert_eq!(odf_text(" x ", &mut after), " x ");
        assert_eq!(odf_text(" <y", &mut after), "<text:s/>&lt;y");
        let mut n = parse(format!("<text:p>{}</text:p>", odf_line(" \u{1F600}   z")).as_bytes()).unwrap();
        odf_spaces(&mut n);
        assert_eq!(n.children.iter().map(|c| c.attr("text:c").unwrap_or("1").to_string()).collect::<Vec<_>>(), ["1", "2"]);
    }

    #[test]
    fn characters_xml_does_not_allow_are_left_out() {
        assert_eq!(esc("a\u{1}b\u{B}c\u{FFFF}d\te\nf<&>\""), "abcd\te\nf&lt;&amp;&gt;&quot;");
        assert_eq!(esc("emoji 😀 é"), "emoji 😀 é");
    }
}
