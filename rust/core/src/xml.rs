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
pub fn parse(bytes: &[u8]) -> Result<Node, String> {
    let mut reader = Reader::from_reader(bytes);
    let mut stack: Vec<Node> = Vec::new();
    let mut root: Option<Node> = None;
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf).map_err(|e| format!("XML error: {e}"))? {
            Event::Start(e) => stack.push(element(&e)),
            Event::Empty(e) => {
                let n = element(&e);
                match stack.last_mut() {
                    Some(p) => p.push_child(n),
                    None => root = Some(n),
                }
            }
            Event::End(_) => {
                let n = stack.pop().ok_or("unbalanced XML")?;
                match stack.last_mut() {
                    Some(p) => p.push_child(n),
                    None => root = Some(n),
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
                    let ch = r.resolve_char_ref().map_err(|e| format!("XML error: {e}"))?;
                    match ch {
                        Some(c) => p.push_text(c.encode_utf8(&mut [0u8; 4])),
                        None => match quick_xml::escape::resolve_predefined_entity(&r) {
                            Some(s) => p.push_text(s),
                            None => p.push_text(&format!("&{};", &*r)),
                        },
                    }
                }
            }
            Event::CData(t) => {
                if let Some(p) = stack.last_mut() {
                    p.push_text(&t.xml10_content());
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    root.ok_or_else(|| "empty XML document".to_string())
}

/// Escapes text for XML content and attribute values.
pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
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
