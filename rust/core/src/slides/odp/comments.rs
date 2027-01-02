//! The comments of a page of an .odp file (`slides::comments`).

use super::*;
use crate::slides::comments::{in_order, SlideComment};

const NOTE: &str = "office:annotation";

/// The name of a comment: the one that the file gives, or its number on the page.
fn name(n: &Node, i: usize) -> String {
    n.attr("office:name").map_or_else(|| format!("#{i}"), str::to_string)
}

fn words(n: &Node) -> String {
    n.all("text:p").into_iter().map(plain).collect::<Vec<_>>().join("\n")
}

fn paras(text: &str) -> Vec<Node> {
    text.split('\n').map(|l| parse_fragment(&format!("<text:p>{}</text:p>", odf_line(l)))).collect()
}

fn mark(n: &mut Node, done: bool) {
    n.set_attr("loext:resolved", done.then_some("true"));
}

impl OdpDoc {
    pub(super) fn comments_impl(&self, slide: i32) -> Vec<SlideComment> {
        let Some(page) = self.page(slide) else { return Vec::new() };
        let text = |n: &Node, k: &str| n.child(k).map(plain).unwrap_or_default();
        let all = page.kids(NOTE).enumerate().map(|(i, n)| SlideComment {
            id: name(n, i),
            parent: n.attr("loext:parent-name").unwrap_or_default().into(),
            author: text(n, "dc:creator"),
            initials: ["meta:creator-initials", "loext:sender-initials"].iter().map(|k| text(n, k)).find(|t| !t.is_empty()).unwrap_or_default(),
            date: text(n, "dc:date"),
            text: words(n),
            x: pt(n.attr("svg:x")).map(|v| v / self.page_w),
            y: pt(n.attr("svg:y")).map(|v| v / self.page_h),
            done: n.attr("loext:resolved") == Some("true"),
        });
        in_order(all.collect())
    }

    pub(super) fn put_comment_impl(&mut self, slide: i32, c: &SlideComment) -> Option<String> {
        let all = self.comments_impl(slide);
        let (w, h) = (self.page_w, self.page_h);
        if c.text.trim().is_empty() || !c.parent.is_empty() && !all.iter().any(|o| o.id == c.parent) {
            return None;
        }
        let was = if c.id.is_empty() { None } else { Some(all.iter().find(|o| o.id == c.id)?.clone()) };
        declare_odf_namespaces(&mut self.root);
        declare_ns(&mut self.root, &[("xmlns:dc", "http://purl.org/dc/elements/1.1/"), ("xmlns:meta", "urn:oasis:names:tc:opendocument:xmlns:meta:1.0")]);
        let page = self.page_mut(slide)?;
        // A new name that no comment has; those that are only numbers get one, because the numbers can change.
        let fresh = |page: &Node| (1..).map(|n| format!("__Annotation__{n}")).find(|k| !page.kids(NOTE).any(|a| a.attr("office:name") == Some(k))).unwrap_or_default();
        let id;
        if let Some(was) = was {
            let n = page.children.iter_mut().filter(|n| n.name == NOTE).enumerate().find(|(i, n)| name(n, *i) == c.id)?.1;
            if was.text != c.text {
                remove_children(n, false, |p| matches!(p.name.as_str(), "text:p" | "text:list"));
                for p in paras(&c.text) {
                    n.add(p);
                }
            }
            if was.done != c.done {
                mark(n, c.done);
            }
            if let (true, Some(x), Some(y)) = ((was.x, was.y) != (c.x, c.y), c.x, c.y) {
                n.set_attr("svg:x", Some(&cm(x * w)));
                n.set_attr("svg:y", Some(&cm(y * h)));
            }
            id = c.id.clone();
        } else {
            let mut n = Node::new(NOTE, &[]);
            let mut place = (c.x.unwrap_or(0.02), c.y.unwrap_or(0.02));
            if !c.parent.is_empty() {
                let to = fresh(page);
                let up = page.children.iter_mut().filter(|n| n.name == NOTE).enumerate().find(|(i, n)| name(n, *i) == c.parent)?.1;
                if up.attr("office:name").is_none() {
                    up.set_attr("office:name", Some(&to));
                }
                n.set_attr("loext:parent-name", up.attr("office:name").map(str::to_string).as_deref());
                place = (pt(up.attr("svg:x")).map_or(place.0, |v| v / w), pt(up.attr("svg:y")).map_or(place.1, |v| v / h));
            }
            id = fresh(page);
            n.set_attr("office:name", Some(&id));
            n.set_attr("svg:x", Some(&cm(place.0.clamp(0.0, 1.0) * w)));
            n.set_attr("svg:y", Some(&cm(place.1.clamp(0.0, 1.0) * h)));
            if c.done {
                mark(&mut n, true);
            }
            n.add(text_el("dc:creator", &[], &c.author));
            n.add(text_el("dc:date", &[], &crate::slides::comments::wall(&c.date)));
            n.add(text_el("meta:creator-initials", &[], &c.short()));
            for p in paras(&c.text) {
                n.add(p);
            }
            // The notes page is the last thing of a page.
            let at = page.children.iter().position(|k| k.name == "presentation:notes").unwrap_or(page.children.len());
            page.insert(at, n);
        }
        self.bump();
        Some(id)
    }

    pub(super) fn remove_comment_impl(&mut self, slide: i32, id: &str) -> bool {
        let gone: HashSet<String> = self.comments_impl(slide).into_iter().filter(|c| c.id == id || c.parent == id).map(|c| c.id).collect();
        let Some(page) = self.page_mut(slide).filter(|_| gone.contains(id)) else { return false };
        let at: HashSet<usize> = page.children.iter().enumerate().filter(|(_, n)| n.name == NOTE).enumerate().filter(|(i, (_, n))| gone.contains(&name(n, *i))).map(|(_, (k, _))| k).collect();
        let mut k = 0;
        page.retain_children(|_| {
            k += 1;
            !at.contains(&(k - 1))
        });
        self.bump();
        true
    }
}
