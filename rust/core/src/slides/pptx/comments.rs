//! The comments of a slide in its parts, in the old form and in that of Microsoft 365 (`slides::comments`).

use super::*;
use crate::slides::comments::{in_order, utc, wall, SlideComment};

const P188: &str = "http://schemas.microsoft.com/office/powerpoint/2018/8/main";
const MS: &str = "http://schemas.microsoft.com/office/2018/10/relationships";
/// The places of old comments count 576 to an inch.
const UNIT: f32 = 914_400.0 / 576.0;
const THREAD: &str = "{C676402C-5697-4E1C-873F-D02D1690AC5C}";

/// The parts with the comments of a slide.
struct Lists {
    old: Option<String>,
    new: Option<String>,
}

fn rels_root(entries: &Entries, key: &str) -> Node {
    entry(entries, &rel_key_of(key)).and_then(|b| xml::parse(b).ok()).unwrap_or_else(|| Node::new("Relationships", &[("xmlns", REL_NS)]))
}

fn is_new(rel: &Node) -> bool {
    rel.attr("Type").is_some_and(|t| t.starts_with(MS))
}

fn is_list(rel: &Node) -> bool {
    rel.attr("Type").is_some_and(|t| t.ends_with("/comments"))
}

fn old_id(author: &str, idx: &str) -> String {
    format!("{author}.{idx}")
}

/// The words of a text body.
fn words(body: Option<&Node>) -> String {
    let line = |p: &Node| {
        let mut out = String::new();
        walk_ref(p, &mut |n| match n.name.as_str() {
            "a:t" => out.push_str(&n.text),
            "a:br" => out.push('\n'),
            _ => {}
        });
        out
    };
    body.map(|b| b.kids("a:p").map(line).collect::<Vec<_>>().join("\n")).unwrap_or_default()
}

fn body_xml(text: &str) -> String {
    let p: String = text.split('\n').map(|l| if l.is_empty() { "<a:p/>".into() } else { format!("<a:p><a:r><a:rPr lang=\"en-US\"/><a:t>{}</a:t></a:r></a:p>", esc(l)) }).collect();
    format!("<p188:txBody xmlns:p188=\"{P188}\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:bodyPr/><a:lstStyle/>{p}</p188:txBody>")
}

/// The element of comment or answer `id` in a list of the new form.
fn new_mut<'a>(root: &'a mut Node, id: &str) -> Option<&'a mut Node> {
    for c in root.children.iter_mut().filter(|c| c.name == "p188:cm") {
        if c.attr("id") == Some(id) {
            return Some(c);
        }
        if let Some(r) = c.child_mut("p188:replyLst").and_then(|l| l.children.iter_mut().find(|r| r.attr("id") == Some(id))) {
            return Some(r);
        }
    }
    None
}

impl PptxDoc {
    fn lists(&self, slide: usize) -> Lists {
        let mut out = Lists { old: None, new: None };
        let Some(s) = self.slides.get(slide) else { return out };
        for r in rels_root(&self.entries, &s.key).kids("Relationship").filter(|r| is_list(r)) {
            let Some(t) = r.attr("Target") else { continue };
            let slot = if is_new(r) { &mut out.new } else { &mut out.old };
            *slot = Some(resolve(&s.key, t));
        }
        out
    }

    /// The part with the persons: of the new form or of the old one.
    fn authors_key(&self, new: bool) -> Option<String> {
        let want = if new { "/authors" } else { "/commentAuthors" };
        self.pres_rels.kids("Relationship").find(|r| r.attr("Type").is_some_and(|t| t.ends_with(want))).and_then(|r| r.attr("Target")).map(|t| resolve("ppt/presentation.xml", t))
    }

    /// For each person its name and initials.
    fn authors(&self, new: bool) -> HashMap<String, (String, String)> {
        let Some(root) = self.authors_key(new).and_then(|k| self.part(&k)) else { return HashMap::new() };
        let of = |a: &Node, k: &str| a.attr(k).unwrap_or_default().to_string();
        root.children.iter().map(|a| (of(a, "id"), (of(a, "name"), of(a, "initials")))).collect()
    }

    pub(super) fn comments_impl(&self, slide: i32) -> Vec<SlideComment> {
        let Ok(slide) = usize::try_from(slide) else { return Vec::new() };
        let lists = self.lists(slide);
        let mut all = Vec::new();
        if let Some(root) = lists.old.and_then(|k| self.part(&k)) {
            let who = self.authors(false);
            for c in root.kids("p:cm") {
                let by = c.attr("authorId").unwrap_or_default();
                let (author, initials) = who.get(by).cloned().unwrap_or_default();
                let place = |k: &str, whole: f32| c.child("p:pos").and_then(|p| attr_f(p, k)).map(|v| v * UNIT / whole);
                let parent = first_all(c, "p15:parentCm").map(|p| old_id(p.attr("authorId").unwrap_or_default(), p.attr("idx").unwrap_or_default()));
                all.push(SlideComment {
                    id: old_id(by, c.attr("idx").unwrap_or_default()),
                    parent: parent.unwrap_or_default(),
                    author,
                    initials,
                    date: c.attr("dt").unwrap_or_default().into(),
                    text: c.child("p:text").map(|t| t.text.replace("\r\n", "\n")).unwrap_or_default(),
                    x: place("x", self.w_e),
                    y: place("y", self.h_e),
                    done: false,
                });
            }
        }
        if let Some(root) = lists.new.and_then(|k| self.part(&k)) {
            let who = self.authors(true);
            let of = |c: &Node, parent: &str| {
                let (author, initials) = who.get(c.attr("authorId").unwrap_or_default()).cloned().unwrap_or_default();
                let place = |k: &str, whole: f32| c.child("p188:pos").and_then(|p| attr_f(p, k)).map(|v| v / whole);
                SlideComment {
                    id: c.attr("id").unwrap_or_default().into(),
                    parent: parent.into(),
                    author,
                    initials,
                    date: c.attr("created").filter(|d| !d.is_empty()).map(|d| format!("{}Z", utc(d))).unwrap_or_default(),
                    text: words(c.child("p188:txBody")),
                    x: place("x", self.w_e),
                    y: place("y", self.h_e),
                    done: parent.is_empty() && c.attr("status").is_some_and(|s| s != "active"),
                }
            };
            for c in root.kids("p188:cm") {
                let first = of(c, "");
                let id = first.id.clone();
                all.push(first);
                all.extend(c.child("p188:replyLst").into_iter().flat_map(|l| l.kids("p188:reply")).map(|r| of(r, &id)));
            }
        }
        in_order(all)
    }

    /// Whether a new comment on a slide takes the new form.
    fn takes_new(&self, slide: usize) -> bool {
        let l = self.lists(slide);
        match (l.old, l.new) {
            (_, Some(_)) => true,
            (Some(_), None) => false,
            _ => {
                let any = |p: &str| self.entries.iter().any(|(n, _)| n.starts_with(p));
                !any("ppt/comments/comment") && (any("ppt/comments/modernComment") || self.authors_key(true).is_some())
            }
        }
    }

    pub(super) fn comment_states_impl(&self, slide: i32) -> bool {
        usize::try_from(slide).is_ok_and(|s| self.takes_new(s))
    }

    /// The person in the list of the file, who is added when new, and the next number of an old comment of this person.
    fn author_id(&mut self, c: &SlideComment, new: bool) -> (String, i64) {
        let key = self.authors_key(new).unwrap_or_else(|| {
            let key = if new { "ppt/authors.xml" } else { "ppt/commentAuthors.xml" };
            let (kind, name) = if new { (format!("{MS}/authors"), "authors") } else { (format!("{REL_TYPE}/commentAuthors"), "commentAuthors") };
            self.pres_rels.add(Node::new("Relationship", &[("Id", if new { "rIdAuthors" } else { "rIdCmAuthors" }), ("Type", &kind), ("Target", &format!("{name}.xml"))]));
            ct_add(&mut self.entries, key, if new { "application/vnd.ms-powerpoint.authors+xml" } else { "application/vnd.openxmlformats-officedocument.presentationml.commentAuthors+xml" });
            self.rels_dirty = true;
            key.to_string()
        });
        let mut root = self.part(&key).unwrap_or_else(|| if new { Node::new("p188:authorLst", &[("xmlns:p188", P188)]) } else { Node::new("p:cmAuthorLst", &[("xmlns:p", "http://schemas.openxmlformats.org/presentationml/2006/main")]) });
        let at = root.children.iter().position(|a| a.attr("name") == Some(&c.author) && (c.initials.is_empty() || a.attr("initials") == Some(&c.initials)));
        let at = at.unwrap_or_else(|| {
            let id = if new { format!("{{{}}}", edit_util::uuid_upper()) } else { (root.children.iter().filter_map(|a| a.attr("id")?.parse::<i64>().ok()).max().unwrap_or(-1) + 1).to_string() };
            let mut a = Node::new(if new { "p188:author" } else { "p:cmAuthor" }, &[("id", &id), ("name", &c.author), ("initials", &c.short())]);
            if new {
                a.set_attr("userId", Some(&c.author));
                a.set_attr("providerId", Some("None"));
            } else {
                a.set_attr("lastIdx", Some("0"));
                a.set_attr("clrIdx", Some(&id));
            }
            root.add(a);
            root.children.len() - 1
        });
        let a = &mut root.children[at];
        let id = a.attr("id").unwrap_or_default().to_string();
        let last = a.attr("lastIdx").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0).clamp(0, i64::from(u32::MAX) - 1) + 1;
        if !new {
            a.set_attr("lastIdx", Some(&last.to_string()));
        }
        set_entry(&mut self.entries, &key, head(&root).into_bytes());
        (id, last)
    }

    /// The part with the comments of a slide, which is made when the slide has none.
    fn list_key(&mut self, slide: usize, new: bool) -> String {
        let l = self.lists(slide);
        if let Some(k) = if new { l.new } else { l.old } {
            return k;
        }
        let (name, kind, ct) = if new {
            let id = self.slides[slide].id_node.attr("id").and_then(|v| v.parse::<u32>().ok()).unwrap_or(256);
            (format!("modernComment_{id:X}_{:X}", self.creation_id(slide)), format!("{MS}/comments"), "application/vnd.ms-powerpoint.comments+xml")
        } else {
            (format!("comment{}", max_numbered(&self.entries, "ppt/comments/comment", ".xml") + 1), format!("{REL_TYPE}/comments"), "application/vnd.openxmlformats-officedocument.presentationml.comments+xml")
        };
        let mut key = format!("ppt/comments/{name}.xml");
        let mut n = 1;
        while self.entries.iter().any(|(e, _)| *e == key) {
            n += 1;
            key = format!("ppt/comments/{name}_{n}.xml");
        }
        let list = if new {
            format!("<p188:cmLst xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"{REL_TYPE}\" xmlns:p188=\"{P188}\"/>")
        } else {
            format!("<p:cmLst {NS}/>")
        };
        set_entry(&mut self.entries, &key, head(&parse_frag(&list)).into_bytes());
        ct_add(&mut self.entries, &key, ct);
        let s_key = self.slides[slide].key.clone();
        let mut rels = rels_root(&self.entries, &s_key);
        let mut id = String::from("rIdComments");
        while rels.children.iter().any(|r| r.attr("Id") == Some(&id)) {
            id.push('_');
        }
        rels.add(Node::new("Relationship", &[("Id", &id), ("Type", &kind), ("Target", &format!("../comments/{}", after_last(&key, '/')))]));
        set_entry(&mut self.entries, &rel_key_of(&s_key), head(&rels).into_bytes());
        self.rels_dirty = true;
        key
    }

    fn creation_id(&self, slide: usize) -> u32 {
        first_all(&self.slides[slide].root, "p14:creationId").and_then(|c| c.attr("val")?.parse().ok()).unwrap_or(0)
    }

    pub(super) fn put_comment_impl(&mut self, slide: i32, c: &SlideComment) -> Option<String> {
        let at = usize::try_from(slide).ok().filter(|s| *s < self.slides.len())?;
        if c.text.trim().is_empty() {
            return None;
        }
        let all = self.comments_impl(slide);
        let lists = self.lists(at);
        if !c.id.is_empty() {
            let was = all.iter().find(|o| o.id == c.id)?;
            for key in [lists.old, lists.new].into_iter().flatten() {
                let Some(mut root) = self.part(&key) else { continue };
                let (w, h) = (self.w_e, self.h_e);
                if let Some(n) = new_mut(&mut root, &c.id) {
                    if was.text != c.text {
                        let body = parse_frag(&body_xml(&c.text));
                        match n.children.iter().position(|b| b.name == "p188:txBody") {
                            Some(i) => n.children[i] = body,
                            None => n.add(body),
                        }
                    }
                    if was.done != c.done && c.parent.is_empty() {
                        n.set_attr("status", c.done.then_some("resolved"));
                    }
                    if let (true, Some(x), Some(y)) = ((was.x, was.y) != (c.x, c.y), c.x, c.y) {
                        if let Some(p) = n.child_mut("p188:pos") {
                            p.set_attr("x", Some(&((x * w) as i64).to_string()));
                            p.set_attr("y", Some(&((y * h) as i64).to_string()));
                        }
                    }
                } else if let Some(n) = root.children.iter_mut().find(|n| n.name == "p:cm" && old_id(n.attr("authorId").unwrap_or_default(), n.attr("idx").unwrap_or_default()) == c.id) {
                    if was.text != c.text {
                        set_node_text(n.child_or_add("p:text"), &c.text);
                    }
                    if let (true, Some(x), Some(y)) = ((was.x, was.y) != (c.x, c.y), c.x, c.y) {
                        let p = n.child_or_insert(0, "p:pos");
                        p.set_attr("x", Some(&((x * w / UNIT).round() as i64).to_string()));
                        p.set_attr("y", Some(&((y * h / UNIT).round() as i64).to_string()));
                    }
                } else {
                    continue;
                }
                set_entry(&mut self.entries, &key, head(&root).into_bytes());
                self.version += 1;
                self.rels_dirty = true;
                return Some(c.id.clone());
            }
            return None;
        }
        // An answer stands in the list of its comment.
        let parent = if c.parent.is_empty() { None } else { Some(all.iter().find(|o| o.id == c.parent)?) };
        let new = match parent {
            Some(p) => lists.new.as_ref().and_then(|k| self.part(k)).is_some_and(|mut r| new_mut(&mut r, &p.id).is_some()),
            None => self.takes_new(at),
        };
        let (x, y) = (c.x.or(parent.and_then(|p| p.x)).unwrap_or(0.02).clamp(0.0, 1.0), c.y.or(parent.and_then(|p| p.y)).unwrap_or(0.02).clamp(0.0, 1.0));
        let (by, idx) = self.author_id(c, new);
        let key = self.list_key(at, new);
        let mut root = self.part(&key)?;
        let id;
        if new {
            id = format!("{{{}}}", edit_util::uuid_upper());
            let (tag, more) = match parent {
                Some(_) => ("reply", String::new()),
                None => {
                    let cmd = "http://schemas.microsoft.com/office/powerpoint/2013/main/command";
                    let sld = self.slides[at].id_node.attr("id").unwrap_or("256");
                    let marks = format!("<pc:sldMkLst xmlns:pc=\"{cmd}\"><pc:docMk/><pc:sldMk cId=\"{}\" sldId=\"{sld}\"/></pc:sldMkLst>", self.creation_id(at));
                    ("cm", format!("{marks}<p188:pos x=\"{}\" y=\"{}\"/>", (x * self.w_e) as i64, (y * self.h_e) as i64))
                }
            };
            let n = parse_frag(&format!("<p188:{tag} xmlns:p188=\"{P188}\" id=\"{id}\" authorId=\"{by}\" created=\"{}\">{more}{}</p188:{tag}>", esc(&utc(&c.date)), body_xml(&c.text)));
            match parent {
                Some(p) => {
                    let to = new_mut(&mut root, &p.id)?;
                    // The answers stand before the text of the comment.
                    let at = to.children.iter().position(|b| b.name == "p188:txBody").unwrap_or(to.children.len());
                    to.child_or_insert(at, "p188:replyLst").add(n);
                }
                None => root.add(n),
            }
        } else {
            id = old_id(&by, &idx.to_string());
            let more = parent.and_then(|p| p.id.rsplit_once('.')).map(|(a, i)| {
                format!("<p:extLst><p:ext uri=\"{THREAD}\"><p15:threadingInfo xmlns:p15=\"http://schemas.microsoft.com/office/powerpoint/2012/main\" timeZoneBias=\"0\"><p15:parentCm authorId=\"{}\" idx=\"{}\"/></p15:threadingInfo></p:ext></p:extLst>", esc(a), esc(i))
            });
            root.add(parse_frag(&format!(
                "<p:cm {NS} authorId=\"{}\" dt=\"{}\" idx=\"{idx}\"><p:pos x=\"{}\" y=\"{}\"/><p:text>{}</p:text>{}</p:cm>",
                esc(&by),
                esc(&wall(&c.date)),
                (x * self.w_e / UNIT).round() as i64,
                (y * self.h_e / UNIT).round() as i64,
                esc(&c.text),
                more.unwrap_or_default()
            )));
        }
        set_entry(&mut self.entries, &key, head(&root).into_bytes());
        self.version += 1;
        self.rels_dirty = true;
        Some(id)
    }

    pub(super) fn remove_comment_impl(&mut self, slide: i32, id: &str) -> bool {
        let all = self.comments_impl(slide);
        if !all.iter().any(|c| c.id == id) {
            return false;
        }
        let gone: HashSet<&str> = all.iter().filter(|c| c.id == id || c.parent == id).map(|c| c.id.as_str()).collect();
        let lists = self.lists(slide as usize);
        for key in [lists.old, lists.new].into_iter().flatten() {
            let Some(mut root) = self.part(&key) else { continue };
            root.retain_children(|c| match c.name.as_str() {
                "p:cm" => !gone.contains(old_id(c.attr("authorId").unwrap_or_default(), c.attr("idx").unwrap_or_default()).as_str()),
                "p188:cm" => !gone.contains(c.attr("id").unwrap_or_default()),
                _ => true,
            });
            for c in &mut root.children {
                if let Some(l) = c.child_mut("p188:replyLst") {
                    l.retain_children(|r| !gone.contains(r.attr("id").unwrap_or_default()));
                }
                c.retain_children(|l| l.name != "p188:replyLst" || !l.children.is_empty());
            }
            if root.children.iter().any(|c| matches!(c.name.as_str(), "p:cm" | "p188:cm")) {
                set_entry(&mut self.entries, &key, head(&root).into_bytes());
            } else {
                self.drop_list(slide as usize, &key);
            }
        }
        self.version += 1;
        self.rels_dirty = true;
        true
    }

    /// Removes a list without comments with its links.
    fn drop_list(&mut self, slide: usize, key: &str) {
        remove_entry(&mut self.entries, key);
        let s_key = self.slides[slide].key.clone();
        let mut rels = rels_root(&self.entries, &s_key);
        rels.retain_children(|r| !(is_list(r) && r.attr("Target").is_some_and(|t| resolve(&s_key, t) == key)));
        set_entry(&mut self.entries, &rel_key_of(&s_key), head(&rels).into_bytes());
        drop_type(&mut self.entries, key);
    }

    /// Gives a copy of a slide (part `key`, with the links of the first one) comments of its own.
    pub(super) fn own_comments(entries: &mut Entries, key: &str) {
        let mut rels = rels_root(entries, key);
        let mut changed = false;
        for r in rels.children.iter_mut().filter(|r| is_list(r)) {
            let Some(from) = r.attr("Target").map(|t| resolve(key, t)) else { continue };
            let Some(mut list) = entry(entries, &from).and_then(|b| xml::parse(b).ok()) else { continue };
            if is_new(r) {
                walk_mut(&mut list, &mut |n| {
                    if matches!(n.name.as_str(), "p188:cm" | "p188:reply") {
                        n.set_attr("id", Some(&format!("{{{}}}", edit_util::uuid_upper())));
                    }
                });
            }
            let base = from.trim_end_matches(".xml").trim_end_matches(|c: char| c.is_ascii_digit()).to_string();
            let to = (1..).map(|n| format!("{base}{n}.xml")).find(|k| !entries.iter().any(|(e, _)| e == k)).unwrap_or_default();
            ct_add(
                entries,
                &to,
                if is_new(r) { "application/vnd.ms-powerpoint.comments+xml" } else { "application/vnd.openxmlformats-officedocument.presentationml.comments+xml" },
            );
            set_entry(entries, &to, head(&list).into_bytes());
            r.set_attr("Target", Some(&format!("/{to}")));
            changed = true;
        }
        if changed {
            set_entry(entries, &rel_key_of(key), head(&rels).into_bytes());
        }
    }

    /// Removes the comments of a slide that goes.
    pub(super) fn drop_comments(&mut self, slide: usize) {
        let l = self.lists(slide);
        for key in [l.old, l.new].into_iter().flatten() {
            self.drop_list(slide, &key);
        }
    }
}

fn drop_type(entries: &mut Entries, part: &str) {
    if let Some(mut ct) = entry(entries, "[Content_Types].xml").and_then(|b| xml::parse(b).ok()) {
        ct.retain_children(|c| c.attr("PartName") != Some(&format!("/{part}")));
        set_entry(entries, "[Content_Types].xml", head(&ct).into_bytes());
    }
}
