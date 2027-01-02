//! Text edits in a shape of an .odp slide that keep the look of the words that stay.

use super::super::retext::{cut, retext, Piece};
use super::*;

/// Where words are: the spans and links around them, outermost first and without their content.
#[derive(Clone, Default)]
pub(super) struct At {
    pub(super) shells: Vec<Node>,
    /// The element itself, for something that is not words.
    node: Option<Node>,
    /// Which element holds the words, so that two texts of one element become one piece.
    holder: usize,
}

impl Piece<At> {
    /// The names of the styles of the spans around the words, outermost first.
    pub(super) fn span_styles(&self) -> Vec<&str> {
        self.data.shells.iter().filter(|n| n.name == "text:span").filter_map(|n| n.attr("text:style-name")).collect()
    }

    /// The name of the style of the innermost span around the words.
    pub(super) fn span_style(&self) -> Option<String> {
        self.data.shells.iter().rev().find(|n| n.name == "text:span").and_then(|n| n.attr("text:style-name")).map(str::to_string)
    }
}

fn shell(n: &Node) -> Node {
    Node { name: n.name.clone(), attrs: n.attrs.clone(), ..Default::default() }
}

pub(super) fn pieces_of(p: &Node) -> Vec<Piece<At>> {
    fn words(out: &mut Vec<Piece<At>>, t: &str, shells: &[Node], holder: usize) {
        match out.last_mut() {
            Some(l) if !l.atom && l.data.holder == holder => l.text.push_str(t),
            _ => out.push(Piece { text: t.into(), atom: false, data: At { shells: shells.to_vec(), node: None, holder } }),
        }
    }
    fn walk(n: &Node, shells: &mut Vec<Node>, count: &mut usize, out: &mut Vec<Piece<At>>) {
        let me = *count;
        if n.order.is_empty() && !n.text.is_empty() {
            words(out, &n.text, shells, me);
        }
        let plain_order: Vec<Item> = (0..n.children.len()).map(Item::Child).collect();
        for item in if n.order.is_empty() { &plain_order } else { &n.order } {
            match item {
                Item::Text(t) => words(out, t, shells, me),
                Item::Child(i) => {
                    let Some(c) = n.children.get(*i) else { continue };
                    match c.name.as_str() {
                        "#text" => words(out, &c.text, shells, me),
                        "text:s" => {
                            let k = c.attr("text:c").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).min(10_000);
                            words(out, &" ".repeat(k), shells, me);
                        }
                        "text:tab" => words(out, "\t", shells, me),
                        "text:line-break" => out.push(Piece { text: "\n".into(), atom: true, data: At { shells: shells.clone(), node: Some(c.clone()), holder: 0 } }),
                        "text:span" | "text:a" => {
                            *count += 1;
                            shells.push(shell(c));
                            let from = out.len();
                            walk(c, shells, count, out);
                            if out.len() == from {
                                // An empty span holds the look of words to come.
                                out.push(Piece { text: String::new(), atom: false, data: At { shells: shells.clone(), node: None, holder: *count } });
                            }
                            shells.pop();
                            *count += 1;
                        }
                        "text:note" | "office:annotation" => out.push(Piece { text: String::new(), atom: true, data: At { shells: shells.clone(), node: Some(c.clone()), holder: 0 } }),
                        _ => out.push(Piece { text: plain(c), atom: true, data: At { shells: shells.clone(), node: Some(c.clone()), holder: 0 } }),
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(p, &mut Vec::new(), &mut 1, &mut out);
    out
}

fn push_text(n: &mut Node, t: &str) {
    n.text.push_str(t);
    n.order.push(Item::Text(t.into()));
}

/// Words as the content of `n`. XML readers join spaces, so more than one goes into text:s.
fn put_words(n: &mut Node, t: &str, after_space: &mut bool) {
    let mut run = String::new();
    let mut it = t.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            ' ' if *after_space => {
                let mut k = 1;
                while it.next_if_eq(&' ').is_some() {
                    k += 1;
                }
                if !run.is_empty() {
                    push_text(n, &std::mem::take(&mut run));
                }
                n.add(Node::new("text:s", &[("text:c", &format!("{k}"))]));
            }
            '\t' => {
                if !run.is_empty() {
                    push_text(n, &std::mem::take(&mut run));
                }
                n.add(Node::new("text:tab", &[]));
                *after_space = false;
            }
            c => {
                run.push(c);
                *after_space = c == ' ';
            }
        }
    }
    if !run.is_empty() {
        push_text(n, &run);
    }
}

fn put_pieces(p: &mut Node, pieces: Vec<Piece<At>>) {
    p.children.clear();
    p.order.clear();
    p.text.clear();
    let mut after_space = true;
    for q in pieces {
        let mut shells = q.data.shells;
        let Some(mut inner) = shells.pop() else {
            match q.data.node {
                Some(n) => p.add(n),
                None => put_words(p, &q.text, &mut after_space),
            }
            continue;
        };
        match q.data.node {
            Some(n) => inner.add(n),
            None => put_words(&mut inner, &q.text, &mut after_space),
        }
        while let Some(mut outer) = shells.pop() {
            outer.add(inner);
            inner = outer;
        }
        p.add(inner);
    }
}

fn set_words(p: &mut Node, text: &str) {
    let old = pieces_of(p);
    if old.iter().map(|q| q.text.as_str()).collect::<String>() == text {
        return;
    }
    let last = old.iter().rev().find(|q| !q.atom).map(|q| At { node: None, ..q.data.clone() });
    let mut new = retext(old, text, last.clone().unwrap_or_default(), |a| At { shells: a.shells.clone(), node: Some(Node::new("text:line-break", &[])), holder: 0 });
    if let (true, Some(l)) = (new.is_empty(), last.filter(|l| !l.shells.is_empty())) {
        new.push(Piece { text: String::new(), atom: false, data: l });
    }
    put_pieces(p, new);
}

fn holds_paras(name: &str) -> bool {
    matches!(name, "text:list" | "text:list-item" | "text:list-header" | "text:section" | "text:p" | "text:h" | "text:span" | "text:a")
}

impl OdpDoc {
    /// The element that holds the text of the shape with this line, and the paths of its paragraphs.
    fn body_of(&self, ref_id: i64) -> Option<(Vec<usize>, Vec<Vec<usize>>)> {
        let mut path = self.ref_path(ref_id)?;
        while node_at(&self.root, &path).is_some_and(|n| holds_paras(&n.name)) {
            path.pop()?;
        }
        let root = node_at(&self.root, &path)?;
        let paras = paragraphs(root, &Some(path.clone())).into_iter().filter_map(|p| p.path).collect();
        Some((path, paras))
    }

    pub(super) fn set_paras_impl(&mut self, ref_id: i64, edits: &[ParaEdit]) -> bool {
        let Some((root, paras)) = self.body_of(ref_id) else { return false };
        if paras.is_empty() {
            return false;
        }
        let none = [ParaEdit::default()];
        let edits = if edits.is_empty() { &none[..] } else { edits };
        if edits.len() == paras.len() && edits.iter().enumerate().all(|(i, e)| e.from == i) {
            for (e, path) in edits.iter().zip(&paras) {
                if let Some(p) = node_at_mut(&mut self.root, path) {
                    set_words(p, &e.text);
                }
            }
            self.filled(&root);
            self.bump();
            return true;
        }
        // Another number of paragraphs: each one gets a list of its own around it, like the one it had.
        let mut blocks: Vec<Node> = Vec::new();
        for e in edits {
            let path = &paras[e.from.min(paras.len() - 1)];
            let Some(mut n) = node_at(&self.root, path).cloned() else { continue };
            set_words(&mut n, &e.text);
            for k in (root.len() + 1..path.len()).rev() {
                let Some(mut outer) = node_at(&self.root, &path[..k]).map(shell) else { continue };
                // A paragraph that is not the first one of its item goes on in a new item.
                outer.attrs.retain(|(a, _)| a != "xml:id" && a != "text:id");
                outer.add(n);
                n = outer;
            }
            blocks.push(n);
        }
        let Some(body) = node_at_mut(&mut self.root, &root) else { return false };
        let at = body.children.iter().position(|c| matches!(c.name.as_str(), "text:p" | "text:h" | "text:list" | "text:section")).unwrap_or(0);
        let mut kids: Vec<Node> = std::mem::take(&mut body.children);
        kids.retain(|c| !matches!(c.name.as_str(), "text:p" | "text:h" | "text:list" | "text:section"));
        kids.splice(at.min(kids.len())..at.min(kids.len()), blocks);
        set_children(body, kids);
        self.filled(&root);
        self.bump();
        true
    }

    /// The place of the layout around `path` is no empty one any more. With the mark of an empty place, LibreOffice shows its
    /// own words there and leaves the new ones out of a show.
    pub(super) fn filled(&mut self, path: &[usize]) {
        for k in 1..=path.len() {
            if let Some(n) = node_at_mut(&mut self.root, &path[..k]).filter(|n| n.attr("presentation:placeholder").is_some()) {
                n.set_attr("presentation:placeholder", None);
            }
        }
    }

    pub(super) fn format_text_impl(&mut self, ref_id: i64, from: usize, to: usize, f: &LineFmt) {
        let Some(path) = self.ref_path(ref_id) else { return };
        let Some(p) = node_at(&self.root, &path).cloned() else { return };
        let mut made: Vec<(Option<String>, String)> = Vec::new();
        let mut pieces = pieces_of(&p);
        if pieces.iter().all(|q| q.text.is_empty()) && pieces.iter().all(|q| q.atom) {
            pieces.push(Piece { text: String::new(), atom: false, data: At::default() });
        }
        let new: Vec<Piece<At>> = cut(pieces, from, to)
            .into_iter()
            .map(|(mut q, inside)| {
                if !inside || q.atom {
                    return q;
                }
                let k = q.data.shells.iter().rposition(|n| n.name == "text:span");
                let old = k.and_then(|k| q.data.shells[k].attr("text:style-name")).map(str::to_string);
                let name = match made.iter().find(|m| m.0 == old) {
                    Some(m) => m.1.clone(),
                    None => {
                        let n = self.letter_style(old.as_deref(), f);
                        made.push((old, n.clone()));
                        n
                    }
                };
                match k {
                    Some(k) => q.data.shells[k].set_attr("text:style-name", Some(&name)),
                    None => q.data.shells.push(Node::new("text:span", &[("text:style-name", &name)])),
                }
                q
            })
            .collect();
        if let Some(p) = node_at_mut(&mut self.root, &path) {
            put_pieces(p, new);
        }
        self.bump();
    }

    pub(super) fn ensure_text_impl(&mut self, slide: i32, id: i32) -> bool {
        let Some(mut path) = self.page_path(slide) else { return false };
        let Some((i, _)) = self.node_at_id(slide, id) else { return false };
        path.push(i);
        let Some(n) = node_at_mut(&mut self.root, &path) else { return false };
        let holder = match n.name.as_str() {
            "draw:custom-shape" | "draw:rect" | "draw:ellipse" => n,
            "draw:frame" => match n.child_mut("draw:text-box") {
                Some(b) => b,
                None => return false,
            },
            _ => return false,
        };
        if holder.all("text:p").is_empty() && holder.all("text:h").is_empty() {
            let at = holder.children.iter().take_while(|c| matches!(c.name.as_str(), "svg:title" | "svg:desc" | "office:event-listeners" | "draw:glue-point")).count();
            holder.children.retain(|c| c.name != "text:list");
            insert_children(holder, at, vec![Node::new("text:p", &[])]);
            self.bump();
        }
        true
    }
}
