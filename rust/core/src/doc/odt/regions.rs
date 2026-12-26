//! Sections of a text and its indexes (contents, pictures, words, books): the paragraphs in them know them, and a save puts them
//! around the paragraphs again.

use super::super::{Para, Region};
use super::{pt, Reader};
use crate::xml::Node;
use std::sync::Arc;

/// Whether an element holds paragraphs and says something about all of them.
pub(super) fn is_region(name: &str) -> bool {
    matches!(
        name,
        "text:section" | "text:index-title" | "text:table-of-content" | "text:illustration-index" | "text:table-index" | "text:object-index" | "text:user-index" | "text:alphabetical-index" | "text:bibliography"
    )
}

impl Reader<'_> {
    /// Whether the section is one that this app wrote for a page of its own.
    fn own_section(&self, n: &Node) -> bool {
        let number = |k: &str, head: &str| n.attr(k).and_then(|v| v.strip_prefix(head)).and_then(|v| v.parse::<u32>().ok());
        let named = number("text:name", "Section");
        named.is_some() && named == number("text:style-name", "Sect") && self.looks.masters.keys().any(|m| m.starts_with("VofficeSection"))
    }

    /// Reads what is in a section or an index.
    #[inline(never)]
    pub(super) fn region(&mut self, n: &Node, list: Option<&str>, top: bool) {
        let outer = self.concealed;
        self.concealed |= n.name == "text:section" && (n.attr("text:display") == Some("none") || n.attr("text:is-hidden") == Some("true"));
        if self.own_section(n) {
            self.block(n, list, false);
            if top {
                self.section_ends.push(self.paras.len());
            }
        } else {
            let from = self.paras.len();
            let region = Arc::new(self.region_of(n));
            let before = self.region.replace(region.clone());
            self.block(n, list, false);
            self.region = before;
            for p in self.paras.iter_mut().skip(from).filter(|p| p.region.is_none()) {
                p.region = Some(region.clone());
            }
        }
        self.concealed = outer;
    }

    fn region_of(&self, n: &Node) -> Region {
        let holds = |c: &Node| matches!(c.name.as_str(), "text:p" | "text:h" | "text:list" | "table:table" | "text:index-body" | "text:change-start" | "text:change-end" | "text:change" | "text:bookmark") || is_region(&c.name) || c.name.starts_with("draw:");
        let mut head = Node { name: n.name.clone(), attrs: n.attrs.iter().filter(|a| a.0 != "xml:id").cloned().collect(), children: n.children.iter().filter(|c| !holds(c)).cloned().collect(), ..Default::default() };
        head.order = (0..head.children.len()).map(crate::xml::Item::Child).collect();
        let mut style = None;
        let (mut cols, mut gap) = (0, 0.0);
        if let Some(name) = n.attr("text:style-name") {
            if let Some(s) = self.section_styles.get(name) {
                let mut s = s.clone();
                if let Some(c) = s.child("style:section-properties").and_then(|p| p.child("style:columns")) {
                    cols = c.attr("fo:column-count").and_then(|v| v.trim().parse::<i32>().ok()).unwrap_or(1).clamp(1, 20);
                    // Without a space of its own, each column has room at its sides.
                    let sides = c.kids("style:column").nth(1).map(|k| 2.0 * pt(k.attr("fo:start-indent")).unwrap_or(0.0));
                    gap = pt(c.attr("fo:column-gap")).or(sides).unwrap_or(0.0).clamp(0.0, 300.0);
                }
                let new = if name.starts_with("Reg_") { name.to_string() } else { format!("Reg_{name}") };
                s.set_attr("style:name", Some(&new));
                // A picture behind the section is a part of the old file.
                s.children.iter_mut().for_each(|p| p.retain_children(|c| c.name != "style:background-image"));
                let mut x = String::new();
                s.to_mixed_xml(&mut x);
                head.set_attr("text:style-name", Some(&new));
                style = Some((new, x));
            }
        }
        // An empty element at the end shows where the paragraphs go.
        head.add(Node::new("here", &[]));
        let mut x = String::new();
        head.to_mixed_xml(&mut x);
        let (open, close) = x.split_once("<here/>").unwrap_or((&x, ""));
        let body = n.child("text:index-body").is_some();
        Region {
            open: format!("{open}{}", if body { "<text:index-body>" } else { "" }),
            close: format!("{}{close}", if body { "</text:index-body>" } else { "" }),
            style,
            inside: self.region.clone(),
            cols,
            gap,
        }
    }
}

/// The sections that are open while the paragraphs are written.
#[derive(Default)]
pub(super) struct Open(Vec<Arc<Region>>);

impl Open {
    /// Closes and opens sections so that those of `p` are open. Gives the text for it, and the styles that are new.
    pub(super) fn go_to(&mut self, p: Option<&Para>, styles: &mut Vec<(String, String)>) -> String {
        let mut want: Vec<Arc<Region>> = Vec::new();
        let mut at = p.and_then(|p| p.region.clone());
        while let Some(r) = at.filter(|_| want.len() < 200) {
            at = r.inside.clone();
            want.push(r);
        }
        want.reverse();
        let same = self.0.iter().zip(&want).take_while(|(a, b)| Arc::ptr_eq(a, b)).count();
        let mut x = String::new();
        while self.0.len() > same {
            if let Some(r) = self.0.pop() {
                x += &r.close;
            }
        }
        for r in want.into_iter().skip(same) {
            x += &r.open;
            if let Some(s) = r.style.as_ref().filter(|s| !styles.iter().any(|o| o.0 == s.0)) {
                styles.push(s.clone());
            }
            self.0.push(r);
        }
        x
    }
}
